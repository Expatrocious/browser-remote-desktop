//! The thread that owns the screen. It looks at the desktop only while somebody is connected, and makes for everybody the
//! pictures their line can take.

use super::eyes::{Eyes, Monitor};
use super::gpu::Gpu;
use super::codec::Codec;
use super::plan::{Area, Moment};
use super::va::Va;
use super::viewer::{Picture, Viewer};
use crate::serve::line::Line;
use crate::session::{self, now};
use anyhow::Result;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};

/// What others want from the thread.
pub enum Ask {
    /// `mark`: the number of the newest event of this browser that was carried out; every picture tells what it was
    /// when the desktop drew it
    Join { id: u64, codec: Codec, line: Arc<Mutex<Line>>, mark: Arc<AtomicU32>, out: Box<dyn FnMut(Event) + Send> },
    Leave(u64),
    /// The browser lost the thread: a whole picture, please.
    Again(u64),
    Speaks(u64, Codec),
    /// The part of the desktop that is on the other screen.
    View(u64, Option<Area>),
    /// Use fewer bytes: coarser while things move, and not so many pictures.
    Saver(u64, bool),
    /// Nobody looks at this page at the moment: no pictures until it is woken.
    Sleep(u64, bool),
    /// Look at this monitor.
    Watch(String),
    /// Look what has changed (a line got free).
    Nothing,
}

/// What a browser is told.
pub enum Event {
    /// What follows is a new film: of this monitor, in this size and kind of video.
    Screen { monitor: Monitor, codec: Codec },
    Picture(Picture, u32),
    /// There is nothing to see at the moment, and why.
    Trouble(String),
}

/// With the privacy screen on, the real monitors show a cover. What can be looked at then is a private copy of each.
pub const COPY: &str = "PRIVACY-";

/// What everybody may know without asking the thread.
#[derive(Default, Clone)]
pub struct State {
    pub monitors: Vec<Monitor>,
    pub watching: Option<String>,
}

#[derive(Clone)]
pub struct Desk {
    ask: mpsc::Sender<Ask>,
    wake: Arc<OwnedFd>,
    state: Arc<Mutex<State>>,
    /// when somebody last touched something, in `session::now` milliseconds
    touched: Arc<AtomicU32>,
}

impl Desk {
    /// `watch`: the monitor to begin with, if it is there. `changed`: told when monitors come, go or change.
    pub fn start(watch: Option<String>, changed: impl Fn(&State) + Send + 'static) -> Result<Desk> {
        let (ask, asked) = mpsc::channel();
        let wake = unsafe {
            let fd = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            Arc::new(OwnedFd::from_raw_fd(fd))
        };
        let desk = Desk { ask, wake, state: Arc::default(), touched: Arc::default() };
        let mine = desk.clone();
        crate::util::part("screen", 2048 * 1024, move || {
            Thread { asked, desk: mine, eyes: None, va: None, viewers: Vec::new(), watch, home: None, seen: None, again: 0.0, trouble: None, no_video: None, left: None, warm: false, keep: std::env::var("RD_WARM").ok().and_then(|w| w.parse().ok()).unwrap_or(WARM), changed: Box::new(changed) }.run()
        })?;
        Ok(desk)
    }

    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
        self.nudge();
    }

    /// The line of a browser may be free now.
    pub fn nudge(&self) {
        let one = 1u64.to_ne_bytes();
        unsafe { libc::write(self.wake.as_raw_fd(), one.as_ptr().cast(), 8) };
    }

    pub fn touched(&self) {
        self.touched.store(now() as u32, Ordering::Relaxed);
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

struct Client {
    id: u64,
    codec: Codec,
    line: Arc<Mutex<Line>>,
    mark: Arc<AtomicU32>,
    marked: u32,
    out: Box<dyn FnMut(Event) + Send>,
    view: Option<Area>,
    chain: Option<Viewer>,
    /// the desktop has a picture this browser was not asked about yet
    news: bool,
    asleep: bool,
    saver: bool,
    /// when its last picture was made
    made: f64,
    /// failures in a row
    bad: u32,
}

/// Time between two pictures for those who want to save bytes.
const SLOWLY: f64 = 1000.0 / 30.0;
/// So long (ms) everything is held ready after the last one has left, and for those who only looked away fifteen times as
/// long. Beginning anew takes a twentieth of a second.
const WARM: f64 = 20_000.0;
/// After so many failures in a row another way is tried.
const ENOUGH: u32 = 5;

impl Client {
    /// When there is something to do for it even if the desktop rests.
    fn wants(&self) -> f64 {
        self.chain.as_ref().and_then(|c| c.wants(now() as u32, self.view, self.saver)).map_or(f64::INFINITY, |w| w as f64)
    }
}

/// The video part of the chip. `RD_VIDEO=off`: as if there were none.
fn video_part(gpu: &Gpu) -> Result<Rc<Va>> {
    anyhow::ensure!(std::env::var("RD_VIDEO").as_deref() != Ok("off"), "switched off");
    Va::open(gpu.node.as_fd())
}

struct Thread {
    asked: mpsc::Receiver<Ask>,
    desk: Desk,
    eyes: Option<Eyes>,
    va: Option<Rc<Va>>,
    viewers: Vec<Client>,
    /// the monitor somebody asked for
    watch: Option<String>,
    /// the one it looked at first: back there whenever it can be
    home: Option<String>,
    /// the monitor the pages have pictures of
    seen: Option<String>,
    /// not before this moment another try to find the desktop
    again: f64,
    trouble: Option<String>,
    /// why this computer makes no video, if it has been said already
    no_video: Option<String>,
    /// since when nobody looks, and whether the chip still holds everything ready for the next one
    left: Option<f64>,
    warm: bool,
    /// (`WARM`; the tests have less patience: RD_WARM)
    keep: f64,
    changed: Box<dyn Fn(&State) + Send>,
}

/// The monitor that was asked for. If it is not there: the one it began with (so whoever looks is not carried off when
/// monitors come and go), a private copy (there is one only while the real monitors are covered), just the first one.
fn which(all: &[Monitor], asked: &Option<String>, home: &Option<String>) -> Option<String> {
    let there = |name: &Option<String>| all.iter().find(|m| Some(&m.name) == name.as_ref());
    there(asked).or_else(|| there(home)).or_else(|| all.iter().find(|m| m.name.starts_with(COPY))).or(all.first()).map(|m| m.name.clone())
}

impl Thread {
    fn run(mut self) {
        loop {
            let wait = self.round();
            let mut fds = [
                libc::pollfd { fd: self.desk.wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.eyes.as_ref().map_or(-1, |e| e.fd()), events: libc::POLLIN, revents: 0 },
            ];
            let left = (wait - now()).max(0.0);
            let time = libc::timespec { tv_sec: (left / 1e3).min(3600.0) as i64, tv_nsec: if left < 3.6e6 { ((left % 1e3) * 1e6) as i64 } else { 0 } };
            unsafe {
                libc::ppoll(fds.as_mut_ptr(), 2, &time, std::ptr::null());
                if fds[0].revents != 0 {
                    let mut n = 0u64;
                    libc::read(self.desk.wake.as_raw_fd(), (&raw mut n).cast(), 8);
                }
            }
        }
    }

    /// Does everything that can be done now. Returns when it wants to be called again at the latest.
    fn round(&mut self) -> f64 {
        while let Ok(a) = self.asked.try_recv() {
            self.listen(a);
        }
        if self.viewers.iter().all(|v| v.asleep) {
            if let Some(e) = &mut self.eyes && e.watching.is_some() {
                e.close();
            }
            // (who comes back soon finds everything still warm)
            let left = *self.left.get_or_insert(now());
            let rest = left + if self.viewers.is_empty() { self.keep } else { self.keep * 15.0 };
            if self.warm && now() >= rest {
                self.viewers.iter_mut().for_each(|v| v.chain = None);
                self.va = None;
                self.warm = false;
                if let Some(e) = &mut self.eyes {
                    e.forget_gpu();
                }
                #[cfg(target_env = "gnu")]
                unsafe { libc::malloc_trim(0) };
            }
            // the monitors are of interest to programs on this computer, too; and a desktop that goes must be let go of
            let news = if let Some(e) = &mut self.eyes {
                e.work().map(|seen| seen.monitors)
            } else if now() < self.again {
                Ok(false)
            } else {
                self.reach()
            };
            match news {
                Ok(true) => self.tell(),
                Ok(false) => {}
                Err(_) => {
                    self.eyes = None;
                    session::forget();
                    self.again = now() + 3000.0;
                }
            }
            let next = if self.eyes.is_none() { self.again } else { f64::INFINITY };
            return if self.warm { rest.min(next) } else { next };
        }
        (self.left, self.warm) = (None, true);
        match self.look() {
            Ok(wait) => {
                self.trouble = None;
                wait
            }
            Err(e) => {
                let why = format!("{e:#}");
                if self.trouble.as_ref() != Some(&why) {
                    eprintln!("screen: {why}");
                    for v in &mut self.viewers {
                        (v.out)(Event::Trouble(why.clone()));
                    }
                    self.trouble = Some(why);
                }
                for v in &mut self.viewers {
                    v.chain = None;
                }
                self.va = None;
                self.eyes = None;
                session::forget();
                self.again = now() + 300.0;
                self.again
            }
        }
    }

    fn listen(&mut self, a: Ask) {
        // (who wants to see something doesn't wait until it would be looked for again anyway)
        if let Ask::Join { .. } | Ask::Sleep(_, false) = a {
            self.again = 0.0;
        }
        match a {
            Ask::Join { id, codec, line, mark, out } => self.viewers.push(Client { id, codec, line, mark, marked: 0, out, view: None, chain: None, news: true, asleep: false, saver: false, made: 0.0, bad: 0 }),
            Ask::Leave(id) => self.viewers.retain(|v| v.id != id),
            Ask::Again(id) => {
                if let Some(v) = self.viewer(id) {
                    v.news = true;
                    if let Some(c) = &mut v.chain {
                        c.again();
                    }
                }
            }
            Ask::Speaks(id, codec) => {
                if let Some(v) = self.viewer(id) && v.codec != codec {
                    (v.codec, v.chain, v.news) = (codec, None, true);
                }
            }
            Ask::View(id, area) => {
                if let Some(v) = self.viewer(id) {
                    v.view = area;
                }
            }
            Ask::Saver(id, on) => {
                if let Some(v) = self.viewer(id) {
                    v.saver = on;
                }
            }
            Ask::Sleep(id, asleep) => {
                let all = self.viewers.iter().all(|v| v.asleep);
                if let Some(v) = self.viewer(id) {
                    (v.asleep, v.news) = (asleep, true);
                }
                // everybody slept, so nobody looked at the desktop meanwhile
                if all && !asleep {
                    self.choose();
                }
            }
            Ask::Watch(name) => {
                self.watch = Some(name);
                self.choose();
                self.tell();
            }
            Ask::Nothing => {}
        }
    }

    fn viewer(&mut self, id: u64) -> Option<&mut Client> {
        self.viewers.iter_mut().find(|v| v.id == id)
    }

    /// A line to the window manager. Returns whether it is a new one.
    fn reach(&mut self) -> Result<bool> {
        if self.eyes.is_some() {
            return Ok(false);
        }
        self.eyes = Some(Eyes::open(session::wayland()?)?);
        Ok(true)
    }

    fn which(&self) -> Option<String> {
        which(&self.eyes.as_ref()?.monitors(), &self.watch, &self.home)
    }

    /// Lets everybody know which monitors there are and which one is looked at (or would be, if somebody looked).
    fn tell(&self) {
        let state = State {
            monitors: self.eyes.as_ref().map(|e| e.monitors()).unwrap_or_default(),
            watching: self.eyes.as_ref().and_then(|e| e.watching.clone()).or_else(|| self.which()).or(self.watch.clone()),
        };
        *self.desk.state.lock().unwrap_or_else(|e| e.into_inner()) = state.clone();
        (self.changed)(&state);
    }

    /// Looks at the right monitor, if there is somebody to look.
    fn choose(&mut self) {
        let name = self.which();
        let Some(eyes) = &mut self.eyes else { return };
        if name == eyes.watching || name.is_none() || self.viewers.iter().all(|v| v.asleep) {
            return;
        }
        if self.home.is_none() && !name.as_ref().is_some_and(|n| n.starts_with(COPY)) {
            self.home = name.clone();
        }
        // (what a page has is of no use for another monitor; after a sleep it is the same one, and still is)
        if name != self.seen {
            self.viewers.iter_mut().for_each(|v| v.chain = None);
            self.seen = name.clone();
        }
        if let Err(e) = eyes.watch(&name.expect("looked at above")) {
            eprintln!("screen: {e:#}");
        }
    }

    fn look(&mut self) -> Result<f64> {
        if self.eyes.is_none() {
            if now() < self.again {
                return Ok(self.again);
            }
            self.reach()?;
            self.choose();
            self.tell();
        }
        let eyes = self.eyes.as_mut().expect("opened above");
        let seen = eyes.work()?;
        if seen.monitors || seen.other || eyes.watching.is_none() {
            if seen.other {
                self.viewers.iter_mut().for_each(|v| v.chain = None);
            }
            self.choose();
            self.tell();
        }
        let eyes = self.eyes.as_mut().expect("still there");
        if seen.picture {
            self.viewers.iter_mut().for_each(|v| (v.news, v.marked) = (true, v.mark.load(Ordering::Relaxed)));
        }
        let mut wait = eyes.deadline().map_or(f64::INFINITY, |t| now() + t.saturating_duration_since(std::time::Instant::now()).as_secs_f64() * 1e3);
        let Some((screen, size)) = eyes.picture() else { return Ok(wait) };
        let gpu = eyes.gpu().expect("a picture lies on it").clone();
        let mut lost = false;
        for v in self.viewers.iter_mut().filter(|v| !v.asleep) {
            let t = now();
            // something new, or something that could be better?
            let due = if v.news || v.chain.is_none() { t } else { v.wants() };
            if due == f64::INFINITY {
                continue;
            }
            let (free, moment, rate) = {
                let l = v.line.lock().unwrap_or_else(|e| e.into_inner());
                let active = (t as u32).wrapping_sub(self.desk.touched.load(Ordering::Relaxed)) < 400;
                (l.free_at(), Moment { now: t as u32, quick: l.quick(), room: l.room(), spare: l.spare(active), view: v.view, saver: v.saver }, l.rate())
            };
            let begin = due.max(free).max(if v.saver { v.made + SLOWLY } else { 0.0 });
            if begin > t {
                wait = wait.min(begin);
                continue;
            }
            let made = (|| -> Result<bool> {
                if v.chain.as_ref().is_none_or(|c| c.size != size) {
                    let video = if v.codec == Codec::Jpeg { None } else {
                        let made = match &self.va {
                            Some(va) => Ok(va.clone()),
                            None => video_part(&gpu),
                        }.and_then(|va| { self.va = Some(va.clone()); Viewer::video(&gpu, &va, v.codec, size) });
                        match made {
                            Ok(c) => Some(c),
                            Err(e) if gpu.lost() => return Err(e),
                            Err(e) => {
                                // it is a little slower that way, but it works
                                let why = format!("{e:#}");
                                if self.no_video.as_ref() != Some(&why) {
                                    eprintln!("screen: no video on this computer, plain pictures instead: {why}");
                                    self.no_video = Some(why);
                                }
                                v.codec = Codec::Jpeg;
                                None
                            }
                        }
                    };
                    v.chain = Some(match video { Some(c) => c, None => Viewer::stills(&gpu, size)? });
                    let monitor = self.desk.state().monitors.iter().find(|m| Some(&m.name) == eyes.watching.as_ref()).cloned().unwrap_or_default();
                    (v.out)(Event::Screen { monitor: Monitor { size, ..monitor }, codec: v.codec });
                }
                let (line, out, mark) = (&v.line, &mut v.out, v.marked);
                v.chain.as_mut().expect("made above").next(screen, &moment, rate, |p| {
                    line.lock().unwrap_or_else(|e| e.into_inner()).sent(now(), p.data.len());
                    out(Event::Picture(p, mark));
                })
            })();
            match made {
                Ok(_) => {
                    (v.news, v.bad, v.made) = (false, 0, t);
                    // look again right away: there may be more to make sharper
                    wait = wait.min(v.wants());
                }
                Err(e) => {
                    eprintln!("screen: a picture failed: {e:#}");
                    (v.chain, v.news) = (None, true);
                    v.bad += 1;
                    if gpu.lost() {
                        lost = true;
                    } else if v.bad > ENOUGH && v.codec != Codec::Jpeg {
                        eprintln!("screen: plain pictures instead of a video from now on");
                        (v.codec, v.bad) = (Codec::Jpeg, 0);
                    } else if v.bad > ENOUGH {
                        return Err(e);
                    }
                    wait = wait.min(now() + 30.0 * v.bad as f64);
                }
            }
        }
        if lost {
            eprintln!("screen: the graphics chip was restarted, beginning again");
            self.viewers.iter_mut().for_each(|v| v.chain = None);
            self.va = None;
            if let Some(e) = &mut self.eyes {
                e.forget_gpu();
            }
            wait = now();
        }
        Ok(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_monitor() {
        let all = |names: &[&str]| names.iter().map(|n| Monitor { name: n.to_string(), ..Default::default() }).collect::<Vec<_>>();
        let pick = |names: &[&str], asked: &str, home: &str| {
            let some = |n: &str| (!n.is_empty()).then(|| n.to_string());
            which(&all(names), &some(asked), &some(home)).unwrap_or_default()
        };
        assert_eq!(pick(&[], "", ""), "");
        assert_eq!(pick(&["A", "B"], "", ""), "A");
        assert_eq!(pick(&["A", "B"], "B", "A"), "B");
        // begun behind the privacy screen: the copy, not the covered one
        assert_eq!(pick(&["A", "PRIVACY-A"], "", ""), "PRIVACY-A");
        // whoever looks already is not carried off by it
        assert_eq!(pick(&["A", "PRIVACY-A"], "", "A"), "A");
        // monitors that sleep go and come back in another order
        assert_eq!(pick(&["B"], "", "A"), "B");
        assert_eq!(pick(&["B", "A"], "", "A"), "A");
        // the one asked for is gone for now
        assert_eq!(pick(&["A", "B"], "C", "B"), "B");
    }
}
