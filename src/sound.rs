//! What the computer plays, for the pages that want to hear it: recorded behind the mixer (so the speakers may be muted),
//! packed as Opus. Runs only while somebody listens, and sends nothing while it is quiet.

use crate::library;
use anyhow::{Result, bail};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Samples a second, and how many of them go into one packet (20 ms).
const RATE: u32 = 48_000;
const PACKET: usize = 960;
const BITS: c_int = 128_000;
/// After so many packets without a sound nothing more is sent until there is one again.
const QUIET: u32 = 25;

library! {
    Pulse from ["libpulse-simple.so.0"] {
        fn pa_simple_new(server: *const c_char, name: *const c_char, dir: c_int, dev: *const c_char, what: *const c_char, spec: *const Spec,
            map: *const c_void, attr: *const Attr, error: *mut c_int) -> *mut c_void;
        fn pa_simple_read(s: *mut c_void, data: *mut c_void, bytes: usize, error: *mut c_int) -> c_int;
        fn pa_simple_free(s: *mut c_void);
    }
}
library! { Words from ["libpulse.so.0"] { fn pa_strerror(error: c_int) -> *const c_char; } }
library! {
    Opus from ["libopus.so.0"] {
        fn opus_encoder_create(rate: i32, channels: c_int, application: c_int, error: *mut c_int) -> *mut c_void;
        fn opus_encode(e: *mut c_void, pcm: *const i16, samples: c_int, out: *mut u8, max: i32) -> i32;
        fn opus_encoder_destroy(e: *mut c_void);
        fn opus_encoder_ctl(e: *mut c_void, what: c_int) -> c_int;
    }
}

#[repr(C)]
struct Spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct Attr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

/// 20 ms of sound.
pub struct Packet<'a> {
    /// empty: it is quiet from here on
    pub opus: &'a [u8],
    /// the same as plain numbers, left and right in turn
    pub pcm: &'a [i16],
}

#[derive(Default)]
struct Wish {
    on: bool,
}

pub struct Sound {
    wish: Arc<(Mutex<Wish>, Condvar)>,
}

impl Sound {
    /// `tell`: gets every packet. `trouble`: why there is none.
    pub fn start(tell: impl Fn(&Packet) + Send + 'static, trouble: impl Fn(&str) + Send + 'static) -> Result<Sound> {
        let wish: Arc<(Mutex<Wish>, Condvar)> = Arc::default();
        let mine = wish.clone();
        crate::util::part("sound", 512 * 1024, move || {
            let mut why = String::new();
            loop {
                {
                    let mut w = mine.0.lock().unwrap_or_else(|e| e.into_inner());
                    while !w.on {
                        w = mine.1.wait(w).unwrap_or_else(|e| e.into_inner());
                    }
                }
                let on = || mine.0.lock().unwrap_or_else(|e| e.into_inner()).on;
                if let Err(e) = listen(&on, &tell, || why.clear()) {
                    let now = format!("{e:#}");
                    if now != why {
                        eprintln!("sound: {now}");
                        trouble(&now);
                        why = now;
                    }
                    std::thread::sleep(Duration::from_millis(700));
                }
            }
        })?;
        Ok(Sound { wish })
    }

    pub fn listen(&self, on: bool) {
        self.wish.0.lock().unwrap_or_else(|e| e.into_inner()).on = on;
        self.wish.1.notify_all();
    }
}

/// Whether this computer has what sound needs.
pub fn ready() -> Result<()> {
    Pulse::get()?;
    Opus::get()?;
    Ok(())
}

struct Encoder(*mut c_void, &'static Opus);

impl Encoder {
    fn new() -> Result<Encoder> {
        let o = Opus::get()?;
        let mut error = 0;
        // (made for short delays: it does not look ahead for speech)
        let e = unsafe { (o.opus_encoder_create)(RATE as i32, 2, 2051, &mut error) };
        if e.is_null() {
            bail!("the Opus encoder does not start ({error})");
        }
        // (a function with any number of arguments, as in C)
        let set: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int = unsafe { std::mem::transmute(o.opus_encoder_ctl as *const c_void) };
        unsafe {
            set(e, 4002, BITS);
            set(e, 4010, 8 as c_int);
        }
        Ok(Encoder(e, o))
    }

    fn encode(&self, pcm: &[i16], out: &mut [u8]) -> Result<usize> {
        let n = unsafe { (self.1.opus_encode)(self.0, pcm.as_ptr(), (pcm.len() / 2) as c_int, out.as_mut_ptr(), out.len() as i32) };
        if n < 0 {
            bail!("the Opus encoder failed ({n})");
        }
        Ok(n as usize)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { (self.1.opus_encoder_destroy)(self.0) };
    }
}

struct Stream(*mut c_void, &'static Pulse);

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe { (self.1.pa_simple_free)(self.0) };
    }
}

fn says(error: c_int) -> String {
    match Words::get() {
        Ok(w) => unsafe { CStr::from_ptr((w.pa_strerror)(error)) }.to_string_lossy().into_owned(),
        Err(_) => format!("error {error}"),
    }
}

fn listen(on: &dyn Fn() -> bool, tell: &impl Fn(&Packet), mut works: impl FnMut()) -> Result<()> {
    let p = Pulse::get()?;
    let encoder = Encoder::new()?;
    let bytes = (PACKET * 4) as u32;
    let (spec, attr) = (Spec { format: 3, rate: RATE, channels: 2 }, Attr { maxlength: bytes * 10, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: bytes });
    let c = |s: &str| CString::new(s).expect("no zero byte in it");
    let (name, what, from) = (c("Remote Desktop"), c("Sound for the browser"), c("@DEFAULT_MONITOR@"));
    let mut error = 0;
    // what the speakers play, whichever they are at the moment
    let s = unsafe { (p.pa_simple_new)(std::ptr::null(), name.as_ptr(), 2, from.as_ptr(), what.as_ptr(), &spec, std::ptr::null(), &attr, &mut error) };
    if s.is_null() {
        bail!("no sound: {}", says(error));
    }
    let s = Stream(s, p);
    let (mut pcm, mut out) = (vec![0i16; PACKET * 2], [0u8; 1500]);
    // (begins quiet: nothing is sent until something plays)
    let mut quiet = QUIET;
    while on() {
        if unsafe { (p.pa_simple_read)(s.0, pcm.as_mut_ptr().cast(), pcm.len() * 2, &mut error) } < 0 {
            bail!("the sound stopped: {}", says(error));
        }
        works();
        if pcm.iter().all(|v| v.unsigned_abs() < 2) {
            quiet = (quiet + 1).min(QUIET + 1);
            if quiet == QUIET {
                tell(&Packet { opus: &[], pcm: &[] });
            }
            if quiet >= QUIET {
                continue;
            }
        } else {
            quiet = 0;
        }
        let n = encoder.encode(&pcm, &mut out)?;
        tell(&Packet { opus: &out[..n], pcm: &pcm });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_a_tone_small() {
        let Ok(e) = Encoder::new() else { return };
        let mut out = [0u8; 1500];
        let mut all = 0;
        for i in 0..50 {
            let pcm: Vec<i16> = (0..PACKET * 2).map(|k| (((i * PACKET + k / 2) as f32 * 0.06).sin() * 9000.0) as i16).collect();
            all += e.encode(&pcm, &mut out).unwrap();
        }
        // a second of it: about 128 kbit
        assert!((8_000..20_000).contains(&all), "{all}");
    }
}
