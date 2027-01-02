//! Everything the chip does for one browser: it looks what differs from what that browser has, plans, and makes the
//! next picture.

use super::gpu::{Gpu, Scanner, Texture, TILE, WITNESSES};
use super::motion::{self, Strip};
use super::plan::{Area, Moment, Moved, Plan};
use super::codec::Codec;
use super::stills::Stills;
use super::va::{Encoder, Va};
use anyhow::Result;
use std::rc::Rc;
use std::time::Instant;

/// A finished picture, or a step on the way to one.
pub struct Picture {
    pub data: Vec<u8>,
    /// It can be read without any other.
    pub key: bool,
    /// A moment on the way of something that moved far: the next one follows at once.
    pub step: bool,
    /// How coarse the new parts are; 0 if it only makes things sharper.
    pub q: u8,
    /// milliseconds it took to look and plan, and to encode
    pub looked: f32,
    pub made: f32,
}

enum Maker {
    Video(Encoder),
    Stills(Stills),
}

/// So many times as many bytes as a video plain pictures need.
const DEAR: f32 = 2.5;
/// More places than this in one packet make more work than they save.
const PLACES: usize = 64;

pub struct Viewer {
    pub codec: Codec,
    pub size: (u32, u32),
    maker: Maker,
    luma: Texture,
    chroma: Texture,
    scan: Scanner,
    plan: Plan,
    fresh: bool,
}

impl Viewer {
    pub fn video(gpu: &Rc<Gpu>, va: &Rc<Va>, codec: Codec, size: (u32, u32)) -> Result<Viewer> {
        let enc = Encoder::new(va, codec, size)?;
        let (y, c) = enc.input()?;
        Ok(Viewer {
            codec, size, luma: gpu.texture(&y)?, chroma: gpu.texture(&c)?, scan: Scanner::new(gpu, size, false)?,
            plan: Plan::new(size.0, size.1, enc.regions(), codec.block()), maker: Maker::Video(enc), fresh: true,
        })
    }

    /// With plain pictures instead of a video.
    pub fn stills(gpu: &Rc<Gpu>, size: (u32, u32)) -> Result<Viewer> {
        let (stills, luma, chroma) = Stills::new(gpu, size)?;
        Ok(Viewer {
            codec: Codec::Jpeg, size, luma, chroma, scan: Scanner::new(gpu, size, true)?,
            plan: Plan::new(size.0, size.1, PLACES, Codec::Jpeg.block()).apart(DEAR), maker: Maker::Stills(stills), fresh: true,
        })
    }

    /// The browser lost the thread: the next picture is a whole one.
    pub fn again(&mut self) {
        self.fresh = true;
    }

    /// When there is something to do even if the desktop rests (things could be sharper, or come from out of sight).
    pub fn wants(&self, now: u32, view: Option<Area>, saver: bool) -> Option<u32> {
        self.plan.wants(now, view, saver)
    }

    pub fn sharp(&self) -> f32 {
        self.plan.sharp()
    }

    /// Makes what the browser should get now. `rate`: of the line, in bytes a millisecond. Every picture goes out through
    /// `send` the moment it is finished. False: there is nothing to send.
    pub fn next(&mut self, screen: &Texture, m: &Moment, rate: f32, mut send: impl FnMut(Picture)) -> Result<bool> {
        let begin = Instant::now();
        let ms = |t: Instant| t.elapsed().as_secs_f32() * 1e3;
        let mut m = *m;
        if self.fresh {
            self.plan.forget();
            m.view = None;
        }
        let may = self.plan.allow(&m);
        self.scan.allow(may.iter().copied());
        let mut found = self.scan.scan(screen, &self.luma, &self.chroma)?.to_vec();
        if self.fresh {
            // whatever the encoder's picture held before: the browser has nothing of it
            found.iter_mut().for_each(|f| *f = super::gpu::Found::new(true, f.detail()));
        }
        let price = self.plan.price_of(&found, &may);
        let reach = self.codec.reach();
        let moved = if self.fresh || reach == 0 || price < 25_000.0 { None } else { self.moved(&found, &may)? };
        // leading a page to its place costs time for every step; worth it only while the line would need longer
        let most = ((price / rate / self.codec.pace()) as i32 + 1).clamp(2, 12);
        let steps = |by: i32| (by.abs() + reach - 1) / reach;
        let moved = moved.filter(|v| steps(v.by) <= most);
        let Some(order) = self.plan.order(&found, &may, moved.as_ref(), &m) else { return Ok(false) };
        let key = std::mem::take(&mut self.fresh);
        let q = order.fresh.unwrap_or(0);

        if let (Some(v), Maker::Video(enc)) = (&moved, &mut self.maker) {
            let steps = steps(v.by);
            for i in 1..steps {
                let t = Instant::now();
                self.scan.relay(screen, &self.luma, &self.chroma, v.area, v.by * i / steps & !1, v.by)?;
                let looked = ms(t);
                let t = Instant::now();
                let coded = enc.encode(false, order.q, &[])?;
                send(Picture { data: coded.data, key: coded.key, step: true, q, looked, made: ms(t) });
            }
            if steps > 1 {
                self.scan.scan(screen, &self.luma, &self.chroma)?;
            }
        }
        let looked = ms(begin);
        let t = Instant::now();
        let (data, key) = match &mut self.maker {
            Maker::Video(enc) => enc.encode(key, order.q, &order.regions).map(|c| (c.data, c.key))?,
            Maker::Stills(s) => (s.make(&self.luma, &self.chroma, &order, self.size)?, key),
        };
        if moved.is_none() {
            self.plan.made(data.len());
        }
        send(Picture { data, key, step: false, q, looked, made: ms(t) });
        Ok(true)
    }

    /// Whether a part of the page was only scrolled, and how far.
    fn moved(&self, found: &[super::gpu::Found], may: &[bool]) -> Result<Option<Moved>> {
        let across = self.scan.across as usize;
        let mut weight = vec![0u32; across];
        for (i, f) in found.iter().enumerate().filter(|(i, f)| f.changed() && may[*i]) {
            weight[i % across] += f.detail() / 64;
        }
        let columns = motion::witnesses(&weight, WITNESSES.min(12));
        let strips = self.scan.strips(&self.luma, &self.chroma, &columns)?;
        let strips: Vec<Strip> = strips.iter().map(|(old, new)| Strip { old, new }).collect();
        let Some(by) = motion::distance(&strips) else { return Ok(None) };
        let (misses, w, h) = self.scan.misses(&self.luma, &self.chroma, (0, by))?;
        let Some(area) = motion::area(misses, |x, y| found[y * across + x].changed() && may[y * across + x], w, h, by) else { return Ok(None) };
        let area = self.within(area, may);
        if area.b <= area.t || (area.b - area.t) <= by.unsigned_abs() {
            return Ok(None);
        }
        let fits = (0..found.len()).map(|i| {
            let (x, y) = (i % across, i / across);
            let inside = (x as u32 * TILE) < area.r && (y as u32 * TILE) < area.b && (x as u32 + 1) * TILE > area.l && (y as u32 + 1) * TILE > area.t;
            inside && found[i].changed() && (0..4).all(|k| misses.get((y * 2 + k / 2) * w + x * 2 + k % 2).is_none_or(|n| *n <= 24))
        }).collect();
        Ok(Some(Moved { area, by, fits }))
    }

    /// Only the part that may come over now.
    fn within(&self, a: Area, may: &[bool]) -> Area {
        let (w, h) = (self.scan.across as usize, self.scan.down as usize);
        let ok = |x: usize, y: usize| may[y * w + x];
        let Some(first) = (0..w * h).find(|i| may[*i]) else { return Area::default() };
        let Some(last) = (0..w * h).rfind(|i| may[*i]) else { return Area::default() };
        let (l, t, r, b) = (first % w, first / w, last % w, last / w);
        debug_assert!(ok(l, t) && ok(r, b));
        Area { l: a.l.max(l as u32 * TILE), t: a.t.max(t as u32 * TILE), r: a.r.min((r as u32 + 1) * TILE).min(self.size.0), b: a.b.min((b as u32 + 1) * TILE).min(self.size.1) }
    }
}
