//! Decides what the next picture holds and how sharp each place of it is. Pure arithmetic: what it is told goes in, a
//! plan comes out.
//!
//! The idea: a change has to be there at once, so it may be coarse if the line is slow; what rests gets sharp in the
//! gaps, the visible part first. All sharpness is on the scale of H.264 (0 perfect, 51 the coarsest).

use super::gpu::{Found, TILE};
use super::va::Region;

/// Nobody sees a difference to the original any more.
pub const SHARP: u8 = 18;
/// On a phone's screen nobody does.
pub const GOOD: u8 = 24;
/// Text can still be read, just.
pub const COARSE: u8 = 38;
/// The browser has nothing there yet, or something that is no longer true.
const NOTHING: u8 = 255;
/// So long a place has to keep still before it is made sharp, in milliseconds: after something that changed once, and
/// where changes follow each other.
const REST: u32 = 38;
const LONG_REST: u32 = 90;
/// What a quick picture may look like: on a phone hardly to be told from a sharp one.
const QUICK: u8 = 28;
/// To save bytes: everything comes once, like this, and is made sharper only if it was much coarser. What moves all the
/// time is coarser.
const MODEST: u8 = 27;
const MODEST_FILM: u8 = 32;

#[derive(Clone, Copy)]
struct Tile {
    /// how sharp what the browser has is
    q: u8,
    /// changes that followed each other quickly: a film, something turning
    run: u8,
    /// changed on the desk, but held back
    waits: bool,
    detail: u32,
    changed: u32,
}

impl Tile {
    /// From when on it is worth making it sharper.
    fn rests(&self) -> u32 {
        self.changed.wrapping_add(if self.run == 0 { REST } else { LONG_REST })
    }
}

/// A rectangle of the desktop in pixels: left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Area {
    pub l: u32,
    pub t: u32,
    pub r: u32,
    pub b: u32,
}

/// What the plan needs to know of the moment.
#[derive(Clone, Copy)]
pub struct Moment {
    /// milliseconds, of any clock that only goes forward
    pub now: u32,
    /// how many bytes the next picture may have to be really quick
    pub quick: usize,
    /// and how many if it would be too coarse otherwise
    pub room: usize,
    /// what may still be added to a picture for sharpening
    pub spare: usize,
    /// the part of the desktop that is on the other screen, if not all of it
    pub view: Option<Area>,
    /// fewer bytes matter more than the last bit of sharpness
    pub saver: bool,
}

/// A part of the page that only moved, and can be led to its new place.
pub struct Moved {
    /// the whole rectangle it moves in, with the lines that came in
    pub area: Area,
    /// how far up, in pixels (down if negative)
    pub by: i32,
    /// for every tile: what it shows now was there before, elsewhere
    pub fits: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// for everything outside the regions
    pub q: u8,
    pub regions: Vec<Region>,
    /// how many bytes we think it will have
    pub guess: usize,
    /// the sharpness changes get, for the numbers on display
    pub fresh: Option<u8>,
    /// tiles that changed, tiles that only got sharper
    pub new: usize,
    pub better: usize,
}

pub struct Plan {
    pub across: usize,
    pub down: usize,
    tiles: Vec<Tile>,
    /// What pictures really cost compared with our table: for something new, for a film, for sharpening.
    learned: [f32; 3],
    /// Predicted bytes of the picture being made, by the same three kinds.
    asked: [f32; 3],
    /// The most places with a sharpness of their own the encoder takes.
    regions: usize,
    /// and the side of the squares it thinks in
    unit: usize,
    /// Only what lies in a region is sent at all, and takes the place of what was there: plain pictures, no video.
    apart: bool,
}

const NEW: usize = 0;
const FILM: usize = 1;
const BETTER: usize = 2;
/// A picture in which nothing happens.
const EMPTY: f32 = 400.0;

/// Bytes for one unit of detail, measured with pages of text (see `Found::detail`).
fn cost(q: u8) -> f32 {
    const AT: [(f32, f32); 7] = [(18.0, 0.02477), (22.0, 0.01993), (26.0, 0.01516), (30.0, 0.01125), (34.0, 0.0080), (38.0, 0.0053), (42.0, 0.0035)];
    let q = (q as f32).clamp(18.0, 42.0);
    let i = (((q - 18.0) / 4.0) as usize).min(5);
    let ((a, x), (b, y)) = (AT[i], AT[i + 1]);
    x + (y - x) * (q - a) / (b - a)
}

impl Plan {
    /// `regions`: how many places the encoder can treat on their own, `unit`: in squares of how many pixels.
    pub fn new(width: u32, height: u32, regions: usize, unit: u32) -> Plan {
        let (across, down) = (width.div_ceil(TILE) as usize, height.div_ceil(TILE) as usize);
        let tile = Tile { q: NOTHING, run: 0, waits: false, detail: 0, changed: 0 };
        Plan { across, down, tiles: vec![tile; across * down], learned: [1.0; 3], asked: [0.0; 3], regions, unit: unit.div_ceil(TILE) as usize, apart: false }
    }

    /// For plain pictures, which need so many times as many bytes as a video.
    pub fn apart(self, dear: f32) -> Plan {
        Plan { apart: true, learned: [dear; 3], ..self }
    }

    fn seen(&self, i: usize, view: Option<Area>) -> bool {
        let Some(v) = view else { return true };
        let (x, y) = ((i % self.across) as u32 * TILE, (i / self.across) as u32 * TILE);
        x < v.r && x + TILE > v.l && y < v.b && y + TILE > v.t
    }

    /// Which tiles may come over with the next look at the screen: all that can be seen, and as many of the others
    /// that wait as there is room for once nothing that can be seen does.
    pub fn allow(&self, m: &Moment) -> Vec<bool> {
        let mut may: Vec<bool> = (0..self.tiles.len()).map(|i| self.seen(i, m.view)).collect();
        if m.view.is_some() {
            let busy = m.saver || self.tiles.iter().zip(&may).any(|(t, v)| *v && t.q > COARSE && t.waits);
            let mut room = if busy { 0.0 } else { m.spare as f32 };
            for (t, v) in self.tiles.iter().zip(may.iter_mut()).filter(|(t, v)| !**v && t.waits) {
                room -= t.detail as f32 * cost(30) * self.learned[NEW];
                if room < 0.0 {
                    break;
                }
                *v = true;
            }
        }
        may
    }

    /// Something has changed out of sight, or a place could be sharper: there is work even if the desktop rests.
    /// The answer is when, in the clock of `now`.
    pub fn wants(&self, now: u32, view: Option<Area>, saver: bool) -> Option<u32> {
        let limit = if saver { MODEST + 3 } else { SHARP };
        self.tiles.iter().enumerate().filter_map(|(i, t)| {
            if saver && !self.seen(i, view) {
                None
            } else if t.waits {
                Some(now)
            } else if t.q > limit && t.q != NOTHING {
                Some(t.rests().max(now))
            } else {
                None
            }
        }).min()
    }

    /// What it would cost to draw everything anew that changed, legible.
    pub fn price_of(&self, found: &[Found], allowed: &[bool]) -> f32 {
        let all: f32 = found.iter().zip(allowed).filter(|(f, a)| **a && f.changed()).map(|(f, _)| f.detail() as f32).sum();
        all * cost(30) * self.learned[NEW]
    }

    /// Makes the plan for a picture whose new parts are `found` (of what `allowed` let through). None: nothing to send.
    pub fn order(&mut self, found: &[Found], allowed: &[bool], moved: Option<&Moved>, m: &Moment) -> Option<Order> {
        if let Some(v) = moved {
            self.moved(v);
        }
        let mut kind = vec![0u8; self.tiles.len()];          // 1 new, 2 a film, 3 to be made sharper, 4 only moved
        let mut detail = [0.0f32; 2];
        let mut new = 0;
        for (i, (t, f)) in self.tiles.iter_mut().zip(found).enumerate() {
            if !f.changed() {
                t.waits = false;
                continue;
            }
            t.detail = f.detail();
            if !allowed[i] {
                t.waits = true;
                t.changed = m.now;
                continue;
            }
            t.waits = false;
            if moved.is_some_and(|v| v.fits[i]) {
                t.changed = m.now;
                t.run = 0;
                kind[i] = 4;
                new += 1;
                continue;
            }
            t.run = if m.now.wrapping_sub(t.changed) < 130 && t.q != NOTHING { t.run.saturating_add(1) } else { 0 };
            t.changed = m.now;
            let film = t.run >= 4;
            kind[i] = 1 + film as u8;
            detail[film as usize] += t.detail as f32;
            new += 1;
        }

        // as sharp as the line can carry it in time
        let (finest, calm) = if m.saver { (MODEST, MODEST_FILM) } else { (SHARP, GOOD) };
        let price = |q: u8| detail[NEW] * cost(q) * self.learned[NEW] + detail[FILM] * cost(q.max(calm)) * self.learned[FILM];
        let within = |room: usize| (finest..=COARSE).find(|q| price(*q) <= room as f32).unwrap_or(COARSE);
        let fresh = match within(m.quick) {
            q if q <= QUICK => q,
            _ => within(m.room).max(QUICK),
        };
        let film = fresh.max(calm);
        self.asked = [detail[NEW] * cost(fresh) * self.learned[NEW], detail[FILM] * cost(film) * self.learned[FILM], 0.0];

        // the rest of the room makes sharper what keeps still
        let mut better = 0;
        let mut goal = SHARP;
        let mut room = m.room as f32 - self.asked[NEW] - self.asked[FILM];
        room = room.min(m.spare as f32);
        if room > 0.0 {
            const ALL: [(u8, u8, bool); 4] = [(GOOD, GOOD + 3, true), (SHARP, SHARP, true), (GOOD, GOOD + 3, false), (SHARP, SHARP, false)];
            let aims = if m.saver { &[(MODEST, MODEST + 3, true)] } else { &ALL[..] };
            'all: for &(aim, limit, inside) in aims {
                if better > 0 {
                    break;                                  // one aim at a time, so the regions stay few
                }
                for i in 0..self.tiles.len() {
                    let t = &self.tiles[i];
                    if kind[i] != 0 || t.q <= limit || t.q == NOTHING || m.now < t.rests() || self.seen(i, m.view) != inside {
                        continue;
                    }
                    let c = t.detail as f32 * cost(aim) * 0.77 * self.learned[BETTER];
                    if c > room && better > 0 {
                        break 'all;
                    }
                    room -= c;
                    self.asked[BETTER] += c;
                    kind[i] = 3;
                    goal = aim;
                    better += 1;
                }
            }
        }
        if new + better == 0 {
            return None;
        }

        // Everything outside the regions gets one sharpness: coarse enough that places which only wait for their turn
        // stay as they are.
        let want = |k: u8| match k {
            1 => fresh,
            2 => film,
            _ => goal,
        };
        let mut base = 0;
        let mut finest = NOTHING;
        for (t, k) in self.tiles.iter().zip(&kind) {
            let plain = *k == 0 || *k == 4;
            let q = if !plain { want(*k) } else if t.q == NOTHING { continue } else { t.q };
            base = base.max(q);
            if !plain {
                finest = finest.min(q);
            }
        }
        // (on their own, all of them need a region)
        let base = if self.apart { 51 } else { base.clamp(SHARP, 51) };
        let mut regions = Vec::new();
        if finest < base {
            // most important first, in case there are too many
            for k in [1u8, 2, 3] {
                let q = want(k);
                if q >= base {
                    continue;
                }
                let left = if self.apart { self.regions } else { self.regions.saturating_sub(regions.len()) };
                for (l, t, r, b) in cover(&kind, k, self.across, self.down, self.unit, left) {
                    for y in t..b {
                        for x in l..r {
                            let i = y * self.across + x;
                            if self.apart {
                                if kind[i] == k || self.tiles[i].q != NOTHING {
                                    self.tiles[i].q = q;
                                }
                            } else if kind[i] == 0 || kind[i] == 4 || kind[i] == k {
                                let old = self.tiles[i].q;
                                if kind[i] == k || old != NOTHING && old > q {
                                    self.tiles[i].q = q;
                                    kind[i] = 255;
                                }
                            }
                        }
                    }
                    regions.push(Region { x: l as u32 * TILE, y: t as u32 * TILE, w: (r - l) as u32 * TILE, h: (b - t) as u32 * TILE, delta: q as i8 - base as i8 });
                }
            }
        }
        for (t, k) in self.tiles.iter_mut().zip(&kind) {
            if self.apart {
                // (each of them had one)
            } else if (1..=3).contains(k) {
                t.q = base;                                 // no region was left for it
            } else if *k == 4 {
                t.q = t.q.max(base);                        // led there without a look at the details
            }
        }
        Some(Order { q: base, regions, guess: (self.asked.iter().sum::<f32>() + EMPTY) as usize, fresh: (new > 0).then_some(fresh), new, better })
    }

    /// The picture is made and has so many bytes: the next guess gets better.
    pub fn made(&mut self, bytes: usize) {
        let all: f32 = self.asked.iter().sum();
        if all < 4000.0 {
            return;
        }
        let ratio = ((bytes as f32 - EMPTY).max(1.0) / all).clamp(0.25, 4.0);
        for (learned, asked) in self.learned.iter_mut().zip(self.asked) {
            let share = asked / all;
            if share > 0.6 {
                *learned = (*learned * ratio.powf(0.5 * share)).clamp(0.1, if self.apart { 12.0 } else { 3.0 });
            }
        }
    }

    /// The browser has lost what it had: everything has to come again.
    pub fn forget(&mut self) {
        for t in &mut self.tiles {
            t.q = NOTHING;
            t.run = 0;
        }
    }

    /// A part of the page has moved: how sharp it is moves with it.
    fn moved(&mut self, v: &Moved) {
        let old: Vec<u8> = self.tiles.iter().map(|t| t.q).collect();
        let side = TILE as i32;
        for (i, t) in self.tiles.iter_mut().enumerate().filter(|(i, _)| v.fits[*i]) {
            let (x, y) = (i % self.across, (i / self.across) as i32);
            let from = (y * side + v.by).div_euclid(side);
            let to = (y * side + v.by + side - 1).div_euclid(side);
            let worst = (from..=to).filter(|f| (0..self.down as i32).contains(f)).map(|f| old[f as usize * self.across + x]).filter(|q| *q != NOTHING).max();
            t.q = worst.unwrap_or(COARSE);
        }
    }

    /// How sharp the visible part is on the whole, for the numbers on display: share of tiles that are as sharp as can be.
    pub fn sharp(&self) -> f32 {
        self.tiles.iter().filter(|t| t.q <= SHARP && !t.waits).count() as f32 / self.tiles.len() as f32
    }
}

/// Covers all tiles of one kind with at most `most` rectangles (left, top, right, bottom, in tiles), as tight as that allows.
fn cover(kind: &[u8], k: u8, across: usize, down: usize, unit: usize, most: usize) -> Vec<(usize, usize, usize, usize)> {
    if most == 0 {
        return Vec::new();
    }
    let mut gap = 0;
    loop {
        let mut done: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut open: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut y = 0;
        while y < down {
            let end = (y + unit).min(down);
            // stretches of this row, small gaps closed
            let mut runs: Vec<(usize, usize)> = Vec::new();
            let mut x = 0;
            while x < across {
                let stop = (x + unit).min(across);
                if (y..end).any(|r| kind[r * across + x..r * across + stop].contains(&k)) {
                    match runs.last_mut() {
                        Some(last) if x - last.1 <= gap => last.1 = stop,
                        _ => runs.push((x, stop)),
                    }
                }
                x = stop;
            }
            let mut still = Vec::new();
            for (l, r) in runs {
                // the same stretch as above, or nearly: the rectangle grows
                let near = |a: usize, b: usize| a.abs_diff(b) <= gap;
                match open.iter().position(|o| near(o.0, l) && near(o.2, r) && o.3 == y) {
                    Some(i) => {
                        let o = open.swap_remove(i);
                        still.push((o.0.min(l), o.1, o.2.max(r), end));
                    }
                    None => still.push((l, y, r, end)),
                }
            }
            done.append(&mut open);
            open = still;
            y = end;
        }
        done.append(&mut open);
        if done.len() <= most {
            return done;
        }
        if gap >= across {
            // rows that differ too much from each other: one rectangle around all
            let all = done.iter().fold((across, down, 0, 0), |a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
            return vec![all];
        }
        gap = if gap == 0 { unit } else { gap * 2 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 3840;
    const H: u32 = 2160;

    fn desk() -> (Plan, Vec<Found>, Vec<bool>) {
        let p = Plan::new(W, H, 32, 16);
        let n = p.across * p.down;
        (p, vec![Found::new(false, 3700); n], vec![true; n])
    }

    fn at(now: u32, room: usize) -> Moment {
        Moment { now, quick: room, room, spare: room, view: None, saver: false }
    }

    fn change(f: &mut [Found], across: usize, x: std::ops::Range<usize>, y: std::ops::Range<usize>) {
        for y in y {
            for x in x.clone() {
                f[y * across + x] = Found::new(true, 3700);
            }
        }
    }

    #[test]
    fn a_small_change_is_sharp_at_once() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        assert!(p.order(&f, &may, None, &at(0, 10_000_000)).is_some_and(|o| o.q == SHARP && o.regions.is_empty() && o.new == 8160));
        f.fill(Found::new(false, 3700));
        assert_eq!(p.order(&f, &may, None, &at(20, 100_000)), None);
        change(&mut f, p.across, 10..12, 5..6);
        let o = p.order(&f, &may, None, &at(40, 100_000)).unwrap();
        assert_eq!((o.q, o.regions.len(), o.new, o.better), (SHARP, 0, 2, 0));
        assert_eq!(p.wants(50, None, false), None);
    }

    #[test]
    fn a_big_change_comes_coarse_and_gets_sharp_when_it_rests() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        let o = p.order(&f, &may, None, &at(0, 250_000)).unwrap();
        assert!((32..=36).contains(&o.q), "{}", o.q);
        assert!(o.guess <= 251_000);
        f.fill(Found::new(false, 3700));
        assert_eq!(p.order(&f, &may, None, &at(20, 250_000)), None);      // too early
        assert_eq!(p.wants(20, None, false), Some(REST));
        // step by step, never more than there is room for, first good, then perfect
        let (mut now, mut steps, mut last) = (REST, 0, 0.0);
        while let Some(o) = p.order(&f, &may, None, &at(now, 250_000)) {
            assert!(o.regions.len() <= 32 && o.better > 0 && o.guess < 260_000, "{o:?}");
            assert!(p.sharp() >= last);
            last = p.sharp();
            now += 40;
            steps += 1;
            assert!(steps < 20);
        }
        assert_eq!(p.sharp(), 1.0);
        assert!(steps >= 4, "{steps}");
        assert_eq!(p.wants(now, None, false), None);
    }

    #[test]
    fn what_keeps_changing_is_left_alone_for_longer() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        p.order(&f, &may, None, &at(0, 250_000)).unwrap();
        p.order(&f, &may, None, &at(40, 250_000)).unwrap();
        assert_eq!(p.wants(50, None, false), Some(40 + LONG_REST));
    }

    #[test]
    fn a_change_while_the_rest_is_still_coarse() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        let coarse = p.order(&f, &may, None, &at(0, 200_000)).unwrap().q;
        f.fill(Found::new(false, 3700));
        change(&mut f, p.across, 20..24, 30..32);
        let o = p.order(&f, &may, None, &at(30, 200_000)).unwrap();
        // the others keep what they have, the new place is sharp at once
        assert_eq!(o.q, coarse);
        assert_eq!(o.regions, [Region { x: 640, y: 960, w: 128, h: 64, delta: SHARP as i8 - coarse as i8 }]);
    }

    #[test]
    fn what_can_be_seen_comes_first() {
        let (mut p, mut f, _) = desk();
        let view = Area { l: 1000, t: 500, r: 2000, b: 1000 };
        let m = |now| Moment { now, quick: 60_000, room: 60_000, spare: 60_000, view: Some(view), saver: false };
        f.fill(Found::new(true, 3700));
        let may = p.allow(&m(0));
        assert!(may[16 * 120 + 40] && !may[0]);
        let o = p.order(&f, &may, None, &m(0)).unwrap();
        assert!(o.new < 700);
        // now the others, as many as there is room for
        for (f, m) in f.iter_mut().zip(&may) {
            *f = Found::new(!m, 3700);
        }
        assert_eq!(p.wants(30, None, false), Some(30));
        let may = p.allow(&m(30));
        let n = may.iter().filter(|m| **m).count();
        assert!(n > 800 && n < 4000, "{n}");
    }

    #[test]
    fn a_film_does_not_get_sharper_than_needed() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 100));
        p.order(&f, &may, None, &at(0, 1_000_000));
        f.fill(Found::new(false, 100));
        change(&mut f, p.across, 10..30, 10..20);
        let mut last = 0;
        for i in 1..10 {
            last = p.order(&f, &may, None, &at(i * 17, 1_000_000)).unwrap().q;
        }
        assert_eq!(last, GOOD);
    }

    #[test]
    fn to_save_bytes_everything_comes_once() {
        let (mut p, mut f, may) = desk();
        let view = Area { l: 0, t: 0, r: W, b: 1000 };
        let m = |now, room| Moment { now, quick: room, room, spare: room, view: Some(view), saver: true };
        f.fill(Found::new(true, 3700));
        // as good as it gets, though the line could take more, and nothing better later
        let o = p.order(&f, &may, None, &m(0, 10_000_000)).unwrap();
        assert_eq!((o.q, o.fresh), (MODEST, Some(MODEST)));
        f.fill(Found::new(false, 3700));
        assert_eq!(p.wants(1000, Some(view), true), None);
        assert!(p.order(&f, &may, None, &m(1000, 10_000_000)).is_none());
        // what was coarse gets better, where somebody looks
        f.fill(Found::new(true, 3700));
        p.order(&f, &may, None, &m(2000, 10_000)).unwrap();
        assert!(p.wants(2001, Some(view), true).is_some());
        f.fill(Found::new(false, 3700));
        let o = p.order(&f, &may, None, &m(3000, 10_000_000)).unwrap();
        assert_eq!((o.new, o.better), (0, p.across * 1000usize.div_ceil(TILE as usize)));
        assert_eq!(p.wants(4000, Some(view), true), None);
        // what changes elsewhere waits until somebody looks there
        change(&mut f, p.across, 5..8, 60..62);
        let may = p.allow(&m(5000, 1_000_000));
        assert!(p.order(&f, &may, None, &m(5000, 1_000_000)).is_none());
        assert_eq!((p.wants(5001, Some(view), true), p.wants(5001, None, true)), (None, Some(5001)));
    }

    #[test]
    fn plain_pictures_leave_nothing_out() {
        let n = Plan::new(W, H, 8, 32).apart(2.0);
        let (mut p, mut f) = (n, vec![Found::new(true, 3700); (W.div_ceil(TILE) * H.div_ceil(TILE)) as usize]);
        let may = vec![true; f.len()];
        let all = |o: &Order| o.regions.iter().map(|r| r.w / TILE * (r.h / TILE)).sum::<u32>() as usize;
        let o = p.order(&f, &may, None, &at(0, 1_000_000)).unwrap();
        assert_eq!((o.q, all(&o)), (51, f.len()));
        // more places than there may be regions: together they still cover each of them
        f.fill(Found::new(false, 3700));
        for i in 0..40 {
            f[i * 97 + 5] = Found::new(true, 3700);
        }
        let o = p.order(&f, &may, None, &at(1000, 1_000_000)).unwrap();
        let covered = |i: usize| { let (x, y) = ((i % p.across) as u32 * TILE, (i / p.across) as u32 * TILE); o.regions.iter().any(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y)) };
        assert!((0..40).all(|i| covered(i * 97 + 5)));
        assert!(o.regions.iter().all(|r| (o.q as i8 + r.delta) as u8 <= COARSE));
    }

    #[test]
    fn it_learns_what_pictures_cost() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        let a = p.order(&f, &may, None, &at(0, 250_000)).unwrap();
        p.made(500_000);
        let b = p.order(&f, &may, None, &at(1000, 250_000)).unwrap();
        assert!(b.q > a.q);
    }

    #[test]
    fn rectangles() {
        let mut k = vec![0u8; 40 * 20];
        for (x, y) in [(3, 2), (4, 2), (3, 3), (4, 3), (30, 15)] {
            k[y * 40 + x] = 1;
        }
        let mut c = cover(&k, 1, 40, 20, 1, 32);
        c.sort();
        assert_eq!(c, [(3, 2, 5, 4), (30, 15, 31, 16)]);
        assert_eq!(cover(&k, 1, 40, 20, 1, 1).len(), 1);
        // in squares of two tiles, as HEVC wants it
        let c = cover(&k, 1, 40, 20, 2, 32);
        assert!(c.iter().all(|r| r.0 % 2 == 0 && r.1 % 2 == 0), "{c:?}");
        // a chequerboard has too many pieces: they grow together, and nothing is left out
        for (i, t) in k.iter_mut().enumerate() {
            *t = ((i % 40 + i / 40) % 2) as u8;
        }
        let c = cover(&k, 1, 40, 20, 1, 32);
        assert!(c.len() <= 32);
        for (i, t) in k.iter().enumerate() {
            let (x, y) = (i % 40, i / 40);
            assert!(*t == 0 || c.iter().any(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3));
        }
    }

    #[test]
    fn a_slow_line_gets_more_time() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        let m = |quick, room| Moment { now: 0, quick, room, spare: room, view: None, saver: false };
        assert!(p.order(&f, &may, None, &m(500_000, 900_000)).unwrap().q < QUICK);
        assert_eq!(p.order(&f, &may, None, &m(250_000, 900_000)).unwrap().q, QUICK);
        assert!((33..=35).contains(&p.order(&f, &may, None, &m(100_000, 240_000)).unwrap().q));
    }

    #[test]
    fn a_page_that_moved_costs_little() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        p.order(&f, &may, None, &at(0, 10_000_000));
        let area = Area { l: 0, t: 320, r: W, b: H };
        let fits = (0..f.len()).map(|i| (10..63).contains(&(i / 120))).collect();
        let o = p.order(&f[..], &may, Some(&Moved { area, by: 100, fits }), &at(30, 200_000)).unwrap();
        // the bar on top and the lines that came in, nothing else
        assert_eq!(o.q, SHARP, "{o:?}");
        assert!(o.guess < 200_000);
        assert_eq!(p.sharp(), 1.0);
    }

    #[test]
    fn sharpness_moves_with_the_page() {
        let (mut p, mut f, may) = desk();
        f.fill(Found::new(true, 3700));
        p.order(&f, &may, None, &at(0, 10_000_000));
        // three rows are coarse; the page moves up by three rows and a bit
        p.tiles[40 * 120..43 * 120].iter_mut().for_each(|t| t.q = 30);
        let fits: Vec<bool> = (0..f.len()).map(|i| (10..60).contains(&(i / 120))).collect();
        p.moved(&Moved { area: Area { l: 0, t: 320, r: W, b: H }, by: 100, fits });
        let rows: Vec<usize> = (0..68).filter(|y| p.tiles[y * 120].q == 30).collect();
        // rows 36 to 39 show something of them now; 40 to 42 show what was below; what did not move is as it was
        assert_eq!(rows, [36, 37, 38, 39]);
        assert_eq!(p.tiles[67 * 120].q, SHARP);
    }
}
