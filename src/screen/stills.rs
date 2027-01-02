//! Plain pictures, for browsers that can't unpack a video and for computers that can't make one: every place that
//! changed goes out as a small JPEG of its own.

use super::gpu::{Gpu, Mirror, Texture};
use super::plan::{Area, Order};
use crate::library;
use crate::util::lock;
use anyhow::{Result, bail};
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

type Ptr = *mut c_void;

library! {
    Turbo from ["libturbojpeg.so.0", "libturbojpeg.so"] {
        fn tjInitCompress() -> Ptr;
        fn tjCompressFromYUVPlanes(h: Ptr, planes: *const *const u8, w: c_int, strides: *const c_int, height: c_int, subsamp: c_int, out: *mut *mut u8, size: *mut c_ulong, quality: c_int, flags: c_int) -> c_int;
        fn tjFree(p: *mut u8);
        fn tjDestroy(h: Ptr) -> c_int;
        fn tjGetErrorStr() -> *const c_char;
    }
}

/// Pictures are not higher than this: several processors work at them side by side, here and in the browser.
const HIGH: u32 = 256;

struct Tool(Ptr);
unsafe impl Send for Tool {}

impl Drop for Tool {
    fn drop(&mut self) {
        if let Ok(t) = Turbo::get() {
            unsafe { (t.tjDestroy)(self.0) };
        }
    }
}

pub struct Stills {
    turbo: &'static Turbo,
    tools: Vec<Mutex<Tool>>,
    mirror: Mirror,
}

/// What has to be read at the same time by several threads: numbers, and memory nobody writes to meanwhile.
struct Job<'a> {
    luma: &'a [u8],
    chroma: &'a [u8],
    /// so many bytes from one row to the next, in both
    row: usize,
    area: Area,
    quality: c_int,
    done: Mutex<Result<Vec<u8>>>,
}

/// How good a JPEG has to be to look like a video of this sharpness.
fn quality(q: u8) -> c_int {
    (92 - (q as c_int - 18) * 31 / 10).clamp(15, 95)
}

impl Stills {
    /// With the two textures to look at the screen with.
    pub fn new(gpu: &Rc<Gpu>, size: (u32, u32)) -> Result<(Stills, Texture, Texture)> {
        let turbo = Turbo::get()?;
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8);
        let tools = (0..workers).map(|_| {
            let t = unsafe { (turbo.tjInitCompress)() };
            if t.is_null() { bail!("no memory for pictures") } else { Ok(Mutex::new(Tool(t))) }
        }).collect::<Result<_>>()?;
        let (mirror, luma, chroma) = Mirror::new(gpu, size)?;
        Ok((Stills { turbo, tools, mirror }, luma, chroma))
    }

    /// All places of the order, in one packet: how many, then place and length of each, then the pictures.
    pub fn make(&self, luma: &Texture, chroma: &Texture, order: &Order, size: (u32, u32)) -> Result<Vec<u8>> {
        let mut jobs = Vec::new();
        let areas: Vec<Area> = order.regions.iter().map(|r| Area { l: r.x, t: r.y, r: r.x + r.w, b: r.y + r.h }).collect();
        self.mirror.fetch(luma, chroma, &areas)?;
        for (a, r) in areas.iter().zip(&order.regions) {
            let quality = quality((order.q as i8 + r.delta) as u8);
            for t in (a.t..a.b.min(size.1)).step_by(HIGH as usize) {
                let (luma, chroma, row) = self.mirror.place(a.l, t);
                let area = Area { l: a.l, t, r: a.r.min(size.0), b: (t + HIGH).min(a.b).min(size.1) };
                jobs.push(Job { luma, chroma, row, area, quality, done: Mutex::new(Ok(Vec::new())) });
            }
        }
        let (next, turbo) = (AtomicUsize::new(0), self.turbo);
        let work = |tool: &Mutex<Tool>| {
            let tool = lock(tool);
            while let Some(j) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                *lock(&j.done) = one(turbo, &tool, j);
            }
        };
        let pixels: u32 = jobs.iter().map(|j| (j.area.r - j.area.l) * (j.area.b - j.area.t)).sum();
        // (for something small it is quicker not to call anybody)
        let helpers = if pixels < 200_000 { 0 } else { self.tools.len().min(jobs.len()) - 1 };
        let work = &work;
        std::thread::scope(|s| {
            for t in self.tools[1..].iter().take(helpers) {
                s.spawn(move || work(t));
            }
            work(&self.tools[0]);
        });
        let (mut out, mut data) = ((jobs.len() as u16).to_le_bytes().to_vec(), Vec::new());
        for j in jobs {
            let one = j.done.into_inner().unwrap_or_else(|e| e.into_inner())?;
            out.extend((j.area.l as u16).to_le_bytes());
            out.extend((j.area.t as u16).to_le_bytes());
            out.extend((one.len() as u32).to_le_bytes());
            data.extend(one);
        }
        out.extend(data);
        Ok(out)
    }
}

fn one(turbo: &Turbo, tool: &Tool, j: &Job) -> Result<Vec<u8>> {
    let (w, h) = ((j.area.r - j.area.l) as usize, (j.area.b - j.area.t) as usize);
    let (half, rows) = (w.div_ceil(2), h.div_ceil(2));
    anyhow::ensure!(j.luma.len() >= (h - 1) * j.row + w, "a place outside of the picture");
    // the library wants the two parts of the colour on their own
    let (mut u, mut v) = (Vec::with_capacity(half * rows), Vec::with_capacity(half * rows));
    for r in 0..rows {
        let row = &j.chroma[r * j.row..][..half * 2];
        u.extend(row.iter().step_by(2));
        v.extend(row.iter().skip(1).step_by(2));
    }
    let (planes, strides) = ([j.luma.as_ptr(), u.as_ptr(), v.as_ptr()], [j.row as c_int, half as c_int, half as c_int]);
    let (mut at, mut size) = (std::ptr::null_mut(), 0);
    unsafe {
        let bad = (turbo.tjCompressFromYUVPlanes)(tool.0, planes.as_ptr(), w as c_int, strides.as_ptr(), h as c_int, 2, &mut at, &mut size, j.quality, 0) != 0;
        let data = if bad || at.is_null() {
            let why = (turbo.tjGetErrorStr)();
            Err(anyhow::anyhow!("a picture could not be packed: {}", if why.is_null() { "?".into() } else { CStr::from_ptr(why).to_string_lossy() }))
        } else {
            Ok(std::slice::from_raw_parts(at, size as usize).to_vec())
        };
        if !at.is_null() {
            (turbo.tjFree)(at);
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharper_means_better() {
        assert_eq!(quality(18), 92);
        assert!((20..=51).all(|q| quality(q) <= quality(q - 1)) && quality(51) >= 15);
    }
}
