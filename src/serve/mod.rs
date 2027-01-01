//! The server: one house with a door, and a conversation with every page that came through it.

pub mod desktop;
pub mod files;
pub mod http;
pub mod line;
pub mod login;
pub mod page;
pub mod talk;
pub mod theme;
pub mod wish;
pub mod ws;

use crate::hypr;
use crate::input::hands::Hands;
use crate::screen::desk::{Ask, Desk, State};
use crate::session;
use crate::util::lock;
use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use talk::Talk;

/// Everybody who is here at the moment.
#[derive(Default)]
pub struct Hub {
    talks: Mutex<Vec<Arc<Talk>>>,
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
                let s = s.clone();
                handle.spawn(async move { h.hub.tell(&desktop::monitors(&s).await) });
            }
        })?;
        let house = Arc::new(House {
            home: std::env::var_os("RD_HOME").map(PathBuf::from).unwrap_or_else(session::home).canonicalize()?,
            door: login::Door::new(places.password.clone(), Some(places.state.join("sessions.json"))),
            page: page::Page::new(std::env::var_os("RD_PAGE").map(PathBuf::from)),
            hub: Hub::default(), overview: Default::default(), next: AtomicU64::new(1), desk, hands,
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
    }

    /// Where else this page can reach us, and what lets it in there.
    pub fn second_way(&self, _session: &str) -> Value {
        Value::Null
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
}

/// Runs until the program is told to stop.
pub async fn run(places: Places) -> Result<()> {
    let house = House::open(&places)?;
    if !house.door.has_password() {
        anyhow::bail!("No password is set yet: run remote-desktop password ({} is missing)", places.password.display());
    }
    // Only this computer can knock here. Others come through Tailscale's own door, which knows who they are.
    let door = tokio::net::TcpListener::bind(("127.0.0.1", places.port)).await.with_context(|| format!("port {}", places.port))?;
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
