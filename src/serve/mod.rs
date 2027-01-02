//! The server: one house with a door, and a conversation with every page that came through it.

pub mod control;
pub mod desktop;
pub mod files;
pub mod http;
pub mod line;
pub mod login;
pub mod page;
pub mod quic;
pub mod talk;
pub mod theme;
pub mod wish;
pub mod ws;

use crate::clip::{Clip, Copied};
use crate::hypr;
use crate::input::hands::Hands;
use crate::screen::desk::{Ask, Desk, State};
use crate::screen::pointer::{News, Pointer};
use crate::screen::shape::Shape;
use crate::session;
use crate::sound::Sound;
use crate::util::lock;
use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use talk::Talk;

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
    pub clip: Option<Clip>,
    pub direct: quic::Direct,
    pointer: Option<Pointer>,
    sound: Option<Sound>,
    next: AtomicU64,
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
        let handle = tokio::runtime::Handle::current();
        let desk = Desk::start(std::env::var("RD_MONITOR").ok(), move |s| {
            aim.aim(s.watching.clone());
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
            hub: Hub::default(), overview: Default::default(), looking: AtomicBool::new(false), direct: Default::default(), next: AtomicU64::new(1), desk, hands,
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
            if let Some(f) = hypr::number("input:touchpad:scroll_factor").await {
                house.hands.scroll_factor(f);
            }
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

    /// Looks after the pointer and the clipboard while somebody is there.
    fn follow_pointer(&self) {
        let any = self.hub.count() > 0;
        if let Some(p) = &self.pointer {
            p.watch(if any { self.desk.state().watching } else { None });
        }
        if let Some(c) = &self.clip {
            c.watch(any);
        }
    }

    /// Records the sound while somebody wants to hear it.
    pub fn listen(&self) {
        if let Some(s) = &self.sound {
            s.listen(self.hub.all().iter().any(|t| t.hears.load(Relaxed) > 0));
        }
    }

    /// A page is ready to see things.
    pub fn joined(&self, t: &Arc<Talk>) {
        if let Some(s) = &*lock(&self.hub.shape) {
            t.shape(s);
        }
        t.pointer_is(*lock(&self.hub.at));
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
            let closed = Arc::new(tokio::sync::Notify::new());
            let ring = closed.clone();
            let ear = tokio::spawn(async move {
                let _ = hypr::events(|what, _| if what == "closelayer" { ring.notify_one() }).await;
            });
            loop {
                let _ = tokio::time::timeout(Duration::from_millis(400), closed.notified()).await;
                let now = desktop::overview().await;
                if now["open"] != true || house.hub.count() == 0 {
                    house.looking.store(false, Relaxed);
                    house.hub.tell(&now);
                    break;
                }
            }
            ear.abort();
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
        json!({ "version": env!("CARGO_PKG_VERSION"), "watching": self.state().watching, "pages": pages })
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
    tokio::spawn(control::listen(house.clone()));
    tokio::spawn(quic::keep(house.clone()));
    eprintln!("remote desktop on http://127.0.0.1:{}", places.port);
    loop {
        match door.accept().await {
            Ok((io, _)) => {
                tokio::spawn(http::serve(house.clone(), io));
            }
            Err(e) => {
                eprintln!("server: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}
