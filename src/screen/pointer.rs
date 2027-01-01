//! What the pointer looks like and where it is. The page draws it itself, on top of the picture, so it follows the finger
//! at once instead of after a trip to the computer and back.
//!
//! On a connection and a thread of its own: if this does not work somewhere, everything else still does.

use super::shape::{Found, Piece, Shape, Theme};
use crate::session;
use anyhow::{Context as _, Result};
use std::os::fd::{AsFd as _, AsRawFd as _, FromRawFd as _, OwnedFd};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_output, wl_output::WlOutput, wl_pointer::WlPointer, wl_registry, wl_registry::WlRegistry, wl_seat::WlSeat, wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_image_capture_source_v1::ExtImageCaptureSourceV1, ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_cursor_session_v1::{self, ExtImageCopyCaptureCursorSessionV1}, ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
    ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1, ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1::ZxdgOutputManagerV1, zxdg_output_v1::{self, ZxdgOutputV1}};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1}, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1};

/// Room for two small pictures.
const ROOM: usize = 4 << 20;
/// So far around the pointer we look, in units of the desktop.
const AROUND: i32 = 40;
/// A pointer that turns or blinks is not looked at more often than this.
const REST: Duration = Duration::from_millis(30);

pub enum News {
    Shape(Arc<Shape>),
    /// of 65535 of the monitor; None: it is on another one
    At(Option<(u16, u16)>),
}

pub struct Pointer {
    ask: mpsc::Sender<Option<String>>,
    wake: Arc<OwnedFd>,
}

impl Pointer {
    pub fn start(tell: impl Fn(News) + Send + 'static) -> Result<Pointer> {
        let (ask, asked) = mpsc::channel();
        let wake = unsafe {
            let fd = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            Arc::new(OwnedFd::from_raw_fd(fd))
        };
        let w = wake.clone();
        std::thread::Builder::new().name("pointer".into()).stack_size(512 * 1024).spawn(move || run(asked, w, tell))?;
        Ok(Pointer { ask, wake })
    }

    /// Looks after the pointer on this monitor; None: nobody wants to know.
    pub fn watch(&self, monitor: Option<String>) {
        let _ = self.ask.send(monitor);
        let one = 1u64.to_ne_bytes();
        unsafe { libc::write(self.wake.as_raw_fd(), one.as_ptr().cast(), 8) };
    }
}

fn run(asked: mpsc::Receiver<Option<String>>, wake: Arc<OwnedFd>, tell: impl Fn(News)) {
    let mut wanted: Option<String> = None;
    let mut look: Option<Look> = None;
    let mut again = Instant::now();
    let mut why = String::new();
    loop {
        loop {
            match asked.try_recv() {
                Ok(w) => wanted = w,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if look.as_ref().is_some_and(|l| wanted.as_ref() != Some(&l.monitor)) {
            look = None;
            again = Instant::now();
        }
        let mut wait = Duration::from_secs(3600);
        if let (Some(m), None) = (&wanted, &look) {
            if Instant::now() >= again {
                match Look::open(m) {
                    Ok(l) => {
                        look = Some(l);
                        why.clear();
                    }
                    Err(e) => {
                        let now = format!("{e:#}");
                        if now != why {
                            eprintln!("pointer: {now}");
                            why = now;
                        }
                        again = Instant::now() + Duration::from_secs(2);
                    }
                }
            }
            wait = again.saturating_duration_since(Instant::now());
        }
        if let Some(l) = &mut look {
            match l.work(&tell) {
                Ok(w) => wait = w,
                Err(_) => {
                    look = None;
                    again = Instant::now() + Duration::from_millis(300);
                    wait = Duration::from_millis(300);
                }
            }
        }
        let mut fds = [
            libc::pollfd { fd: wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: look.as_ref().map_or(-1, |l| l.conn.as_fd().as_raw_fd()), events: libc::POLLIN, revents: 0 },
        ];
        unsafe {
            libc::poll(fds.as_mut_ptr(), 2, wait.as_millis().clamp(1, 3_600_000) as i32);
            if fds[0].revents != 0 {
                let mut n = 0u64;
                libc::read(wake.as_raw_fd(), (&raw mut n).cast(), 8);
            }
        }
    }
}

/// What the window manager said.
#[derive(Default)]
struct Seen {
    outputs: Vec<(u32, WlOutput, String)>,
    /// real pixels, and units of the desktop
    pixels: (i32, i32),
    units: (i32, i32),
    at: Option<(i32, i32)>,
    /// every place since the last look began
    trail: Vec<(i32, i32)>,
    moved: bool,
    /// it looks different from now on
    changed: bool,
    over: bool,
    shot: [Half; 2],
}

/// One of the two small pictures: without and with the pointer.
#[derive(Default, Clone, Copy, PartialEq)]
struct Half {
    told: Option<(wl_shm::Format, u32, u32, u32)>,
    done: Option<bool>,
}

struct Shot {
    frames: [ZwlrScreencopyFrameV1; 2],
    buffers: Vec<WlBuffer>,
    /// the corner, in units of the desktop
    corner: (i32, i32),
}

struct Look {
    conn: Connection,
    queue: EventQueue<Seen>,
    seen: Seen,
    monitor: String,
    global: u32,
    output: WlOutput,
    copy: ZwlrScreencopyManagerV1,
    pool: WlShmPool,
    memory: *mut u8,
    shot: Option<Shot>,
    theme: Theme,
    scale: f32,
    /// not before this moment another look
    rest: Instant,
    again: bool,
    tries: u32,
    last: u32,
    /// Is it ever missing in the picture without it? On some monitors (those without a real screen) it is part of it, and
    /// then nobody can tell whether it is hidden.
    apart: bool,
}

impl Drop for Look {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.memory.cast(), ROOM) };
    }
}

impl Look {
    fn open(monitor: &str) -> Result<Look> {
        let conn = session::wayland()?;
        let (globals, mut queue) = registry_queue_init::<Seen>(&conn)?;
        let qh = queue.handle();
        let what = "this window manager does not tell what the pointer looks like";
        let seat: WlSeat = globals.bind(&qh, 1..=7, ())?;
        let follow: ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ()).context(what)?;
        let sources: ExtOutputImageCaptureSourceManagerV1 = globals.bind(&qh, 1..=1, ()).context(what)?;
        let copy: ZwlrScreencopyManagerV1 = globals.bind(&qh, 1..=3, ()).context(what)?;
        let sizes: ZxdgOutputManagerV1 = globals.bind(&qh, 1..=3, ()).context(what)?;
        let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
        let mut seen = Seen::default();
        for g in globals.contents().clone_list() {
            if g.interface == WlOutput::interface().name {
                seen.outputs.push((g.name, globals.registry().bind(g.name, g.version.min(4), &qh, g.name), String::new()));
            }
        }
        queue.roundtrip(&mut seen)?;
        let (global, output, _) = seen.outputs.iter().find(|o| o.2 == monitor).with_context(|| format!("there is no monitor {monitor}"))?;
        let (global, output) = (*global, output.clone());
        // (its pixels are told with the monitors: again for this one alone)
        let _again: WlOutput = globals.registry().bind(global, 2, &qh, 0);
        let _size = sizes.get_xdg_output(&output, &qh, ());
        queue.roundtrip(&mut seen)?;
        anyhow::ensure!(seen.units.0 > 0 && seen.units.1 > 0 && seen.pixels.0 > 0, "the monitor {monitor} has no size");
        // (one that stands upright tells its pixels lying down)
        let scale = seen.pixels.0.max(seen.pixels.1) as f32 / seen.units.0.max(seen.units.1) as f32;
        let about = session::about();
        let size = about.get("XCURSOR_SIZE").and_then(|s| s.parse().ok()).filter(|s| (8..=128).contains(s)).unwrap_or(24);
        let theme = Theme::load(&Theme::usual_places(&session::home()), about.get("XCURSOR_THEME").map_or("default", |s| s), size, scale);
        anyhow::ensure!(!theme.is_empty(), "there is no pointer theme");
        let (fd, memory) = unsafe {
            let fd = libc::memfd_create(c"pointer".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            if libc::ftruncate(fd.as_raw_fd(), ROOM as i64) != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let m = libc::mmap(std::ptr::null_mut(), ROOM, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0);
            if m == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error().into());
            }
            (fd, m.cast::<u8>())
        };
        let pool = shm.create_pool(fd.as_fd(), ROOM as i32, &qh, ());
        let source = sources.create_source(&output, &qh, ());
        let pointer = seat.get_pointer(&qh, ());
        let cursor = follow.create_pointer_cursor_session(&source, &pointer, &qh, ());
        // It would also give the pointer's picture, but Hyprland leaves that empty. That it tells when it changed is enough.
        cursor.get_capture_session(&qh, ());
        queue.flush()?;
        Ok(Look {
            conn, queue, seen, monitor: monitor.to_owned(), global, output, copy, pool, memory, shot: None, theme, scale, rest: Instant::now(),
            again: false, tries: 0, last: u32::MAX, apart: false,
        })
    }

    /// Takes in what came and looks at the pointer if it changed. Gives how long there is nothing to do.
    fn work(&mut self, tell: &impl Fn(News)) -> Result<Duration> {
        const LONG: Duration = Duration::from_secs(3600);
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.seen)?;
        let s = &mut self.seen;
        // (the monitor is gone: nothing may be asked about it any more, not even once)
        if s.over || !s.outputs.iter().any(|o| o.0 == self.global) {
            anyhow::bail!("gone");
        }
        if std::mem::take(&mut s.moved) {
            let of = |v: i32, n: i32| ((v as f32 + 0.5) / n as f32 * 65535.0).clamp(0.0, 65535.0) as u16;
            tell(News::At(s.at.map(|(x, y)| (of(x, s.units.0), of(y, s.units.1)))));
            self.tries = self.tries.min(4);
        }
        if self.shot.is_some() {
            self.develop(tell);
        }
        let s = &mut self.seen;
        if std::mem::take(&mut s.changed) {
            (self.again, self.tries) = (true, 0);
        }
        let now = Instant::now();
        let wait = match s.at {
            Some(at) if self.again && self.shot.is_none() => {
                if now >= self.rest {
                    self.again = false;
                    self.rest = now + REST;
                    self.shoot(at);
                    LONG
                } else {
                    self.rest - now
                }
            }
            _ => LONG,
        };
        self.queue.flush()?;
        Ok(wait)
    }

    fn shoot(&mut self, at: (i32, i32)) {
        // a corner that lies on a whole pixel, or both pictures would be a little blurred against the theme's
        let corner = |v: i32, all: i32| {
            let v = (v - AROUND).clamp(0, (all - 2 * AROUND).max(0));
            (0..20).map(|d| v - d).find(|v| *v >= 0 && { let p = *v as f32 * self.scale; (p - p.round()).abs() < 0.01 }).unwrap_or(0)
        };
        let units = self.seen.units;
        let c = (corner(at.0, units.0), corner(at.1, units.1));
        let (w, h) = ((2 * AROUND + 20).min(units.0 - c.0), (2 * AROUND + 20).min(units.1 - c.1));
        self.seen.shot = Default::default();
        self.seen.trail = vec![at];
        let qh = self.queue.handle();
        let frame = |with: usize| self.copy.capture_output_region(with as i32, &self.output, c.0, c.1, w, h, &qh, with);
        self.shot = Some(Shot { frames: [frame(0), frame(1)], buffers: Vec::new(), corner: c });
    }

    /// Goes on with the two pictures as far as they are.
    fn develop(&mut self, tell: &impl Fn(News)) {
        let halves = self.seen.shot;
        let Some(shot) = &mut self.shot else { return };
        let failed = halves.iter().any(|h| h.done == Some(false));
        if let ([Half { told: Some(a), .. }, Half { told: Some(b), .. }], true, false) = (halves, shot.buffers.is_empty(), failed) {
            let (format, w, h, stride) = a;
            let known = matches!(format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888 | wl_shm::Format::Abgr8888 | wl_shm::Format::Xbgr8888);
            if a == b && known && stride == w * 4 && (stride * h) as usize <= ROOM / 2 {
                let qh = self.queue.handle();
                for (i, f) in shot.frames.iter().enumerate() {
                    let buffer = self.pool.create_buffer((i * ROOM / 2) as i32, w as i32, h as i32, stride as i32, format, &qh, ());
                    f.copy(&buffer);
                    shot.buffers.push(buffer);
                }
                return;
            }
        } else if !failed && halves.iter().any(|h| h.done.is_none()) {
            return;
        }
        let shot = self.shot.take().expect("looked at above");
        shot.frames.iter().for_each(|f| f.destroy());
        shot.buffers.iter().for_each(|b| b.destroy());
        let Some((format, w, h, _)) = halves[0].told.filter(|_| halves.iter().all(|h| h.done == Some(true))) else { return };
        let piece = |i: usize| unsafe { std::slice::from_raw_parts_mut(self.memory.add(i * ROOM / 2).cast::<[u8; 4]>(), (w * h) as usize) };
        let (bare, painted) = (piece(0), piece(1));
        if matches!(format, wl_shm::Format::Abgr8888 | wl_shm::Format::Xbgr8888) {
            bare.iter_mut().chain(painted.iter_mut()).for_each(|p| p.swap(0, 2));
        }
        self.apart |= bare != painted;
        let places: Vec<_> = self.seen.trail.iter().map(|p| (p.0 - shot.corner.0, p.1 - shot.corner.1)).collect();
        let piece = |px| Piece { w: w as usize, h: h as usize, px };
        let shape = match self.theme.find(&piece(bare), &piece(painted), &places) {
            Found::Shape(s) => s,
            Found::Nothing if self.apart => Arc::new(Shape::hidden()),
            Found::Nothing => return,
            Found::Unsure => {
                // (a film runs below it, or it moves on all the time: ever less often)
                self.tries += 1;
                self.again = true;
                self.rest = Instant::now() + REST * self.tries.min(60);
                return;
            }
        };
        self.tries = 0;
        if self.last != shape.id {
            self.last = shape.id;
            tell(News::Shape(shape));
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(s: &mut Self, _: &WlRegistry, e: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_registry::Event::GlobalRemove { name } = e {
            s.outputs.retain(|o| o.0 != name);
        }
    }
}

impl Dispatch<WlOutput, u32> for Seen {
    fn event(s: &mut Self, _: &WlOutput, e: wl_output::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_output::Event::Name { name } => {
                if let Some(o) = s.outputs.iter_mut().find(|o| o.0 == *global) {
                    o.2 = name;
                }
            }
            // (0: the one bound a second time, which is the one that is looked at)
            wl_output::Event::Mode { flags: WEnum::Value(f), width, height, .. } if *global == 0 && f.contains(wl_output::Mode::Current) => s.pixels = (width, height),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, ()> for Seen {
    fn event(s: &mut Self, _: &ZxdgOutputV1, e: zxdg_output_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_output_v1::Event::LogicalSize { width, height } = e {
            // another scale: everything anew
            s.over |= s.units.0 != 0 && s.units != (width, height);
            s.units = (width, height);
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for Seen {
    fn event(s: &mut Self, _: &ExtImageCopyCaptureCursorSessionV1, e: ext_image_copy_capture_cursor_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_image_copy_capture_cursor_session_v1::Event as E;
        match e {
            // what it looks like may have changed while it was elsewhere
            E::Enter => s.changed = true,
            E::Leave => (s.at, s.moved) = (None, true),
            E::Position { x, y } => {
                (s.at, s.moved) = (Some((x, y)), true);
                if s.trail.len() < 8 {
                    s.trail.push((x, y));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Seen {
    fn event(s: &mut Self, _: &ExtImageCopyCaptureSessionV1, e: ext_image_copy_capture_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            ext_image_copy_capture_session_v1::Event::Done => s.changed = true,
            ext_image_copy_capture_session_v1::Event::Stopped => s.over = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for Seen {
    fn event(s: &mut Self, _: &ZwlrScreencopyFrameV1, e: zwlr_screencopy_frame_v1::Event, which: &usize, _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_screencopy_frame_v1::Event as E;
        match e {
            E::Buffer { format: WEnum::Value(f), width, height, stride } => s.shot[*which].told = Some((f, width, height, stride)),
            E::Ready { .. } => s.shot[*which].done = Some(true),
            E::Failed => s.shot[*which].done = Some(false),
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore WlSeat);
delegate_noop!(Seen: ignore WlPointer);
delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ignore ExtImageCopyCaptureFrameV1);
delegate_noop!(Seen: WlShmPool);
delegate_noop!(Seen: ExtImageCopyCaptureManagerV1);
delegate_noop!(Seen: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Seen: ExtImageCaptureSourceV1);
delegate_noop!(Seen: ZwlrScreencopyManagerV1);
delegate_noop!(Seen: ZxdgOutputManagerV1);
