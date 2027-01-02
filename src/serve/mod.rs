//! The server: one house with a door, and a conversation with every page that came through it.

pub mod control;
pub mod desktop;
pub mod files;
pub mod http;
pub mod line;
pub mod login;
pub mod page;
pub mod passkey;
pub mod quic;
pub mod talk;
pub mod theme;
pub mod wish;
pub mod ws;

use crate::clip::{Clip, Copied};
use crate::hypr;
use crate::input::hands::Hands;
use crate::screen::desk::{Ask, Desk, State};
use crate::screen::eyes::Monitor;
use crate::screen::pointer::{News, Pointer};
use crate::screen::shape::Shape;
use crate::session;
use crate::sound::Sound;
use crate::util::{lock, task};
use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use talk::Talk;
use tokio::signal::unix::{SignalKind, signal};

/// Everybody who is here at the moment.
#[derive(Default)]
pub struct Hub {
    talks: Mutex<Vec<Arc<Talk>>>,
    /// what the pointer looks like and where it is
    shape: Mutex<Option<Arc<Shape>>>,
    at: Mutex<Option<(u16, u16)>>,
    /// what was copied last on the desktop
    copied: Mutex<Option<Copied>>,
}

impl Hub {
    pub fn all(&self) -> Vec<Arc<Talk>> {
        lock(&self.talks).clone()
    }

    /// Pages that see the desktop.
    pub fn count(&self) -> usize {
        lock(&self.talks).iter().filter(|t| t.joined.load(Relaxed)).count()
    }

    pub fn find(&self, id: u64) -> Option<Arc<Talk>> {
        lock(&self.talks).iter().find(|t| t.id == id).cloned()
    }

    pub fn tell(&self, v: &Value) {
        self.all().iter().for_each(|t| t.words(v));
    }

    /// Somebody signed out: all pages of that session close.
    pub fn end(&self, session: &str) {
        for t in self.all().iter().filter(|t| t.session == session) {
            t.words(&json!({ "k": "bye" }));
            let t = t.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                t.over.notify_waiters();
                t.over.notify_one();
            });
        }
    }
}

pub struct House {
    pub home: PathBuf,
    pub door: login::Door,
    pub desk: Desk,
    pub hands: Arc<Hands>,
    pub page: page::Page,
    pub hub: Hub,
    pub overview: tokio::sync::Mutex<()>,
    /// somebody looks after the overview of all windows, which is open
    looking: AtomicBool,
    /// hears what happens on the desktop while somebody is here, and rings when a panel closed
    ear: Mutex<Option<tokio::task::AbortHandle>>,
    closed: Arc<tokio::sync::Notify>,
    pub clip: Option<Clip>,
    pub direct: quic::Direct,
    port: u16,
    pointer: Option<Pointer>,
    sound: Option<Sound>,
    next: AtomicU64,
    /// (some of what happens is told by threads that are none of its own)
    tasks: tokio::runtime::Handle,
}

/// Where things lie. The tests put them elsewhere.
pub struct Places {
    pub port: u16,
    pub password: PathBuf,
    pub state: PathBuf,
}

impl Places {
    pub fn usual() -> Places {
        let home = session::home();
        let or = |name: &str, usual: PathBuf| std::env::var_os(name).map(PathBuf::from).unwrap_or(usual);
        Places {
            port: std::env::var("RD_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(6080),
            password: or("RD_HASH_FILE", home.join(".config/remote-desktop/password.scrypt")),
            state: or("RD_STATE", std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/state")).join("remote-desktop")),
        }
    }
}

impl House {
    fn open(places: &Places) -> Result<Arc<House>> {
        let hands = Hands::start();
        let (aim, told) = (hands.clone(), Arc::new(Mutex::new(Weak::<House>::new())));
        let to = told.clone();
        let tasks = tokio::runtime::Handle::current();
        let handle = tasks.clone();
        let desk = Desk::start(std::env::var("RD_MONITOR").ok(), move |s| {
            aim.aim(s.monitors.iter().find(|m| Some(&m.name) == s.watching.as_ref()).cloned());
            if let Some(h) = lock(&to).upgrade() {
                h.follow_pointer();
                let s = s.clone();
                handle.spawn(async move { h.hub.tell(&desktop::monitors(&s).await) });
            }
        })?;
        let to = told.clone();
        let pointer = Pointer::start(move |news| {
            let Some(h) = lock(&to).upgrade() else { return };
            match news {
                News::Shape(s) => {
                    *lock(&h.hub.shape) = Some(s.clone());
                    h.hub.all().iter().filter(|t| t.joined.load(Relaxed)).for_each(|t| t.shape(&s));
                }
                News::At(at) => {
                    *lock(&h.hub.at) = at;
                    h.hands.seen(at);
                    h.hub.all().iter().for_each(|t| t.pointer_is(at));
                }
            }
        });
        let to = told.clone();
        let clip = Clip::start(move |c| {
            let Some(h) = lock(&to).upgrade() else { return };
            let v = copied(&c);
            *lock(&h.hub.copied) = Some(c);
            h.hub.all().iter().filter(|t| t.joined.load(Relaxed)).for_each(|t| t.words(&v));
        });
        let (to, too, number) = (told.clone(), told.clone(), AtomicU32::new(0));
        let sound = Sound::start(move |p| {
            let Some(h) = lock(&to).upgrade() else { return };
            let n = number.fetch_add(1, Relaxed);
            h.hub.all().iter().for_each(|t| t.sound(n, p));
        }, move |why| {
            let Some(h) = lock(&too).upgrade() else { return };
            h.hub.all().iter().filter(|t| t.hears.load(Relaxed) > 0).for_each(|t| t.words(&json!({ "k": "sound", "no": why })));
        });
        let house = Arc::new(House {
            pointer: pointer.inspect_err(|e| eprintln!("pointer: {e:#}")).ok(),
            clip: clip.inspect_err(|e| eprintln!("clipboard: {e:#}")).ok(),
            sound: sound.inspect_err(|e| eprintln!("sound: {e:#}")).ok(),
            home: std::env::var_os("RD_HOME").map(PathBuf::from).unwrap_or_else(session::home).canonicalize()?,
            door: login::Door::new(places.password.clone(), Some(places.state.join("sessions.json"))),
            page: page::Page::new(std::env::var_os("RD_PAGE").map(PathBuf::from)),
            port: places.port, hub: Hub::default(), overview: Default::default(), looking: AtomicBool::new(false), ear: Default::default(), closed: Default::default(), direct: Default::default(), next: AtomicU64::new(1), desk, hands, tasks,
        });
        *lock(&told) = Arc::downgrade(&house);
        Ok(house)
    }

    pub fn begin(self: &Arc<Self>, session: String) -> Arc<Talk> {
        let t = Arc::new(Talk::new(self.next.fetch_add(1, Relaxed), session));
        lock(&self.hub.talks).push(t.clone());
        let second = self.second_way(&t.session);
        t.words(&json!({ "k": "welcome", "id": t.id, "page": self.page.version(), "theme": theme::Theme::now().css(), "second": second }));
        let (house, talk) = (self.clone(), t.clone());
        tokio::spawn(async move {
            talk.words(&desktop::monitors(&house.desk.state()).await);
            talk.words(&desktop::privacy());
            talk.words(&desktop::overview().await);
        });
        t
    }

    pub fn end(&self, t: &Arc<Talk>) {
        self.desk.ask(Ask::Leave(t.id));
        self.hands.leave(t.id);
        lock(&self.hub.talks).retain(|o| o.id != t.id);
        self.follow_pointer();
        self.listen();
    }

    /// Looks after the pointer, the clipboard and the desktop's panels while somebody is there.
    fn follow_pointer(&self) {
        let any = self.hub.count() > 0;
        if let Some(p) = &self.pointer {
            p.watch(if any { self.desk.state().watching } else { None });
        }
        if let Some(c) = &self.clip {
            c.watch(any);
        }
        let ear = &mut *lock(&self.ear);
        if !any {
            if let Some(e) = ear.take() {
                e.abort();
            }
        } else if ear.is_none() {
            let (hands, closed) = (self.hands.clone(), self.closed.clone());
            *ear = Some(self.tasks.spawn(async move {
                loop {
                    hands.panel(None);
                    let _ = hypr::events(|what, of| match what {
                        "openlayer" => hands.panel(Some((of, true))),
                        "closelayer" => {
                            hands.panel(Some((of, false)));
                            closed.notify_waiters();
                        }
                        _ => {}
                    }).await;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }).abort_handle());
        }
    }

    /// Records the sound while somebody wants to hear it.
    pub fn listen(&self) {
        if let Some(s) = &self.sound {
            s.listen(self.hub.all().iter().any(|t| t.hears.load(Relaxed) > 0));
        }
    }

    /// The monitor that is looked at. (Right after the start of this program or of the desktop that takes a moment.)
    pub async fn monitor(&self) -> Option<Monitor> {
        for _ in 0..60 {
            let s = self.state();
            if let Some(m) = s.monitors.iter().find(|m| Some(&m.name) == s.watching.as_ref()) {
                return Some(m.clone());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        None
    }

    /// A page is ready to see things.
    pub fn joined(self: &Arc<Self>, t: &Arc<Talk>) {
        if let Some(s) = &*lock(&self.hub.shape) {
            t.shape(s);
        }
        // (as long as the pointer rests the window manager does not tell by itself where it is)
        let (house, talk) = (self.clone(), t.clone());
        tokio::spawn(async move {
            let Some(m) = house.monitor().await else { return };
            let at = desktop::pointer(&m).await.or(*lock(&house.hub.at));
            *lock(&house.hub.at) = at;
            house.hands.seen(at);
            talk.pointer_is(at);
        });
        if let Some(c) = &*lock(&self.hub.copied) {
            t.words(&copied(&Copied { old: true, ..c.clone() }));
        }
        self.follow_pointer();
    }

    /// All windows are shown, and somebody may end that on the desktop itself, by picking one: the pages hear of it at once.
    pub fn watch_overview(self: &Arc<Self>) {
        if self.looking.swap(true, Relaxed) {
            return;
        }
        let house = self.clone();
        tokio::spawn(async move {
            loop {
                let _ = tokio::time::timeout(Duration::from_millis(400), house.closed.notified()).await;
                let now = desktop::overview().await;
                if now["open"] != true || house.hub.count() == 0 {
                    house.looking.store(false, Relaxed);
                    house.hub.tell(&now);
                    break;
                }
            }
        });
    }

    /// Where else this page can reach us, and what lets it in there.
    pub fn second_way(&self, session: &str) -> Value {
        self.direct.ticket(self, session)
    }

    /// Shows something on the desktop itself.
    pub fn notify(&self, title: &str, words: &str) {
        let mut c = tokio::process::Command::new("notify-send");
        c.args(["-a", "Remote Desktop", "--", title, words]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        c.envs(session::about());
        tokio::spawn(async move {
            let _ = c.status().await;
        });
    }

    pub fn state(&self) -> State {
        self.desk.state()
    }

    /// Everything about this program at the moment, for whoever looks after it.
    pub fn about(&self) -> Value {
        let pages: Vec<Value> = self.hub.all().iter().filter(|t| t.sees()).map(|t| t.about()).collect();
        json!({ "version": env!("CARGO_PKG_VERSION"), "port": self.port, "watching": self.state().watching, "direct": self.direct.port(), "pages": pages })
    }
}

/// How a page is told what was copied. What is long it fetches itself when somebody wants it (`/clip`).
fn copied(c: &Copied) -> Value {
    let short = c.text.as_ref().filter(|t| t.len() <= 16 * 1024);
    json!({ "k": "clip", "text": short, "size": c.text.as_ref().map(String::len), "picture": c.picture, "secret": c.secret, "old": c.old })
}

/// Runs until the program is told to stop.
pub async fn run(places: Places) -> Result<()> {
    let house = House::open(&places)?;
    if !house.door.has_password() {
        anyhow::bail!("No password is set yet: run remote-desktop password ({} is missing)", places.password.display());
    }
    // Only this computer can knock here. Others come through Tailscale's own door, which knows who they are.
    let door = tokio::net::TcpListener::bind(("127.0.0.1", places.port)).await.with_context(|| format!("port {}", places.port))?;
    task("control", control::listen(house.clone()));
    task("direct line", quic::keep(house.clone()));
    eprintln!("remote desktop on http://127.0.0.1:{}", places.port);
    let (mut stop, mut key) = (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?);
    loop {
        let came = tokio::select! {
            c = door.accept() => c,
            _ = stop.recv() => break,
            _ = key.recv() => break,
        };
        match came {
            Ok((io, _)) => {
                tokio::spawn(http::serve(house.clone(), io));
            }
            Err(e) => {
                eprintln!("server: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    house.hands.end();
    Ok(())
}
