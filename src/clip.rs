//! The clipboard, both ways: what is copied on the desktop is offered to the page, and what comes from the page lies on
//! the desktop's clipboard, text or picture.

use crate::session;
use anyhow::{Context as _, Result};
use std::collections::HashMap;
use std::io::Write as _;
use std::os::fd::{AsFd as _, AsRawFd as _, FromRawFd as _, OwnedFd};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1}, ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1}, ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};

/// What we put there carries this mark, so we don't take it for news.
const OURS: &str = "application/x-remote-desktop";
/// Password managers mark what nobody should keep or show.
const SECRET: &str = "x-kde-passwordManagerHint";
const TEXT: [&str; 5] = ["text/plain;charset=utf-8", "text/plain;charset=UTF-8", "UTF8_STRING", "text/plain", "STRING"];
/// Pictures every browser understands, the best first.
const PICTURES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
/// More than this is not read.
pub const MOST: usize = 64 << 20;

/// Something new on the desktop's clipboard.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Copied {
    pub text: Option<String>,
    /// the kind of picture
    pub picture: Option<String>,
    pub secret: bool,
    /// it was there before anybody looked
    pub old: bool,
}

type Things = Vec<(String, Arc<Vec<u8>>)>;

enum Ask {
    Watch(bool),
    Put(Things, oneshot::Sender<bool>),
    Read(&'static [&'static str], oneshot::Sender<Option<(String, Vec<u8>)>>),
}

pub struct Clip {
    ask: mpsc::Sender<Ask>,
    wake: Arc<OwnedFd>,
}

impl Clip {
    pub fn start(tell: impl Fn(Copied) + Send + 'static) -> Result<Clip> {
        let (ask, asked) = mpsc::channel();
        let wake = unsafe {
            let fd = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            Arc::new(OwnedFd::from_raw_fd(fd))
        };
        let w = wake.clone();
        std::thread::Builder::new().name("clipboard".into()).stack_size(512 * 1024).spawn(move || run(asked, w, tell))?;
        Ok(Clip { ask, wake })
    }

    fn say(&self, a: Ask) {
        let _ = self.ask.send(a);
        let one = 1u64.to_ne_bytes();
        unsafe { libc::write(self.wake.as_raw_fd(), one.as_ptr().cast(), 8) };
    }

    /// Whether anybody wants to hear what is copied.
    pub fn watch(&self, on: bool) {
        self.say(Ask::Watch(on));
    }

    async fn put(&self, things: Things) -> Result<()> {
        let (done, when) = oneshot::channel();
        self.say(Ask::Put(things, done));
        match tokio::time::timeout(Duration::from_secs(4), when).await {
            Ok(Ok(true)) => Ok(()),
            _ => anyhow::bail!("the desktop's clipboard did not take it"),
        }
    }

    /// Lies on the desktop's clipboard when this comes back.
    pub async fn put_text(&self, text: &str) -> Result<()> {
        let t = Arc::new(text.as_bytes().to_vec());
        self.put(TEXT.iter().map(|m| (m.to_string(), t.clone())).collect()).await
    }

    pub async fn put_picture(&self, mime: &str, data: Vec<u8>) -> Result<()> {
        anyhow::ensure!(PICTURES.contains(&mime), "this is no picture the desktop knows");
        self.put(vec![(mime.to_owned(), Arc::new(data))]).await
    }

    /// What lies there now, as text or as a picture.
    pub async fn read(&self, picture: bool) -> Option<(String, Vec<u8>)> {
        let (done, when) = oneshot::channel();
        self.say(Ask::Read(if picture { &PICTURES } else { &TEXT }, done));
        tokio::time::timeout(Duration::from_secs(12), when).await.ok()?.ok()?
    }
}

fn run(asked: mpsc::Receiver<Ask>, wake: Arc<OwnedFd>, tell: impl Fn(Copied)) {
    let (mut watching, mut board) = (false, None::<Board>);
    let (mut again, mut why) = (Instant::now(), String::new());
    loop {
        let mut wait = Duration::from_secs(3600);
        loop {
            let a = match asked.try_recv() {
                Ok(a) => a,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            };
            if board.is_none() && !matches!(a, Ask::Watch(_)) {
                board = Board::open().ok();
            }
            match a {
                Ask::Watch(on) => watching = on,
                Ask::Put(things, done) => {
                    let _ = done.send(board.as_mut().is_some_and(|b| b.put(things).is_ok()));
                }
                Ask::Read(kinds, done) => {
                    let _ = done.send(board.as_mut().and_then(|b| b.read(kinds, Duration::from_secs(10))));
                }
            }
        }
        if watching && board.is_none() {
            if Instant::now() >= again {
                match Board::open() {
                    Ok(b) => {
                        board = Some(b);
                        why.clear();
                    }
                    Err(e) => {
                        let now = format!("{e:#}");
                        if now != why {
                            eprintln!("clipboard: {now}");
                            why = now;
                        }
                        again = Instant::now() + Duration::from_secs(2);
                    }
                }
            }
            wait = again.saturating_duration_since(Instant::now());
        }
        if let Some(b) = &mut board {
            match b.work() {
                Ok(Some(news)) if watching => tell(news),
                Ok(_) => {}
                Err(_) => {
                    board = None;
                    session::forget();
                    again = Instant::now() + Duration::from_millis(500);
                    wait = Duration::from_millis(500);
                }
            }
        }
        // nobody listens, and nothing of ours lies there: no connection needed
        if !watching && board.as_ref().is_some_and(|b| b.seen.ours.is_empty()) {
            board = None;
        }
        let mut fds = [
            libc::pollfd { fd: wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: board.as_ref().map_or(-1, |b| b.conn.as_fd().as_raw_fd()), events: libc::POLLIN, revents: 0 },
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

#[derive(Default)]
struct Seen {
    offers: HashMap<ObjectId, Vec<String>>,
    now: Option<ExtDataControlOfferV1>,
    /// how often the clipboard changed hands
    changes: u32,
    /// what lies there from us
    ours: Vec<(ExtDataControlSourceV1, Things)>,
    over: bool,
}

struct Board {
    conn: Connection,
    queue: EventQueue<Seen>,
    seen: Seen,
    manager: ExtDataControlManagerV1,
    device: ExtDataControlDeviceV1,
    told: u32,
}

impl Board {
    fn open() -> Result<Board> {
        let conn = session::wayland()?;
        let (globals, mut queue) = registry_queue_init::<Seen>(&conn)?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=7, ())?;
        let manager: ExtDataControlManagerV1 = globals.bind(&qh, 1..=1, ()).context("this window manager does not share its clipboard")?;
        let device = manager.get_data_device(&seat, &qh, ());
        let mut seen = Seen::default();
        queue.roundtrip(&mut seen)?;
        Ok(Board { conn, queue, seen, manager, device, told: 0 })
    }

    /// Takes in what came. Gives what was copied meanwhile.
    fn work(&mut self) -> Result<Option<Copied>> {
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.seen)?;
        anyhow::ensure!(!self.seen.over, "the clipboard is gone");
        let mut news = None;
        if self.seen.changes != self.told {
            // the first is what was there before we came
            let old = self.told == 0;
            self.told = self.seen.changes;
            let kinds = self.seen.now.as_ref().and_then(|o| self.seen.offers.get(&o.id())).cloned().unwrap_or_default();
            if !kinds.is_empty() && !kinds.iter().any(|k| k == OURS) {
                let secret = kinds.iter().any(|k| k == SECRET);
                // (a picture copied in a browser also comes as text: its address)
                let picture = PICTURES.iter().find(|p| kinds.iter().any(|k| k == *p)).map(|p| p.to_string());
                let text = if picture.is_some() { None } else {
                    self.read(&TEXT, Duration::from_secs(2)).map(|t| String::from_utf8_lossy(&t.1).into_owned()).filter(|t| !t.is_empty())
                };
                if text.is_some() || picture.is_some() {
                    news = Some(Copied { text, picture, secret, old });
                }
            }
        }
        self.queue.flush()?;
        Ok(news)
    }

    fn put(&mut self, mut things: Things) -> Result<()> {
        let qh = self.queue.handle();
        let source = self.manager.create_data_source(&qh, ());
        things.iter().for_each(|t| source.offer(t.0.clone()));
        source.offer(OURS.to_owned());
        things.push((OURS.to_owned(), Arc::new(b"1".to_vec())));
        self.device.set_selection(Some(&source));
        self.seen.ours.push((source, things));
        // who pastes after this gets the new one
        self.queue.roundtrip(&mut self.seen)?;
        Ok(())
    }

    /// What lies there, in the first of these kinds it comes in.
    fn read(&mut self, kinds: &[&str], time: Duration) -> Option<(String, Vec<u8>)> {
        let offer = self.seen.now.clone()?;
        let there = self.seen.offers.get(&offer.id())?;
        let kind = kinds.iter().find(|k| there.iter().any(|t| t == *k))?.to_string();
        if there.iter().any(|k| k == OURS) {
            // (it would wait for ourselves)
            return self.seen.ours.last()?.1.iter().find(|t| t.0 == kind).map(|t| (kind.clone(), t.1.to_vec()));
        }
        let mut ends = [0; 2];
        let (from, to) = unsafe {
            if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return None;
            }
            (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
        };
        offer.receive(kind.clone(), to.as_fd());
        self.queue.flush().ok()?;
        drop(to);
        let (end, mut all, mut part) = (Instant::now() + time, Vec::new(), vec![0u8; 64 * 1024]);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let mut p = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let n = unsafe {
                if left.is_zero() || libc::poll(&mut p, 1, left.as_millis() as i32 + 1) <= 0 {
                    return None;
                }
                libc::read(from.as_raw_fd(), part.as_mut_ptr().cast(), part.len())
            };
            match n {
                0 => return Some((kind, all)),
                1.. => all.extend_from_slice(&part[..n as usize]),
                _ => return None,
            }
            if all.len() > MOST {
                return None;
            }
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Seen {
    fn event(s: &mut Self, _: &ExtDataControlDeviceV1, e: ext_data_control_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_data_control_device_v1::Event as E;
        match e {
            E::DataOffer { id } => {
                s.offers.insert(id.id(), Vec::new());
            }
            E::Selection { id } => {
                // what was offered before is of no use any more
                let keep = id.as_ref().map(|o| o.id());
                if let Some(old) = s.now.take().filter(|o| Some(o.id()) != keep) {
                    s.offers.remove(&old.id());
                    old.destroy();
                }
                s.now = id;
                s.changes += 1;
            }
            // (what is marked with the mouse is nobody's business here)
            E::PrimarySelection { id: Some(o) } if s.now.as_ref() != Some(&o) => {
                s.offers.remove(&o.id());
                o.destroy();
            }
            E::Finished => s.over = true,
            _ => {}
        }
    }

    event_created_child!(Seen, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for Seen {
    fn event(s: &mut Self, me: &ExtDataControlOfferV1, e: ext_data_control_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = e && let Some(o) = s.offers.get_mut(&me.id()) {
            o.push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for Seen {
    fn event(s: &mut Self, me: &ExtDataControlSourceV1, e: ext_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_data_control_source_v1::Event as E;
        match e {
            E::Send { mime_type, fd } => {
                let Some(data) = s.ours.iter().find(|o| o.0 == *me).and_then(|o| o.1.iter().find(|t| t.0 == mime_type)).map(|t| t.1.clone()) else { return };
                let mut to = std::fs::File::from(fd);
                unsafe { libc::fcntl(to.as_raw_fd(), libc::F_SETFL, 0) };
                // (whoever reads it may take its time)
                if data.len() <= 4096 {
                    let _ = to.write_all(&data);
                } else {
                    let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(move || to.write_all(&data));
                }
            }
            E::Cancelled => {
                s.ours.retain(|o| o.0 != *me);
                me.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(Seen: ignore WlSeat);
delegate_noop!(Seen: ExtDataControlManagerV1);
