//! Who may come in: the password, the sessions of those who gave it, and tickets that carry a session over to the
//! second connection of a page.

use crate::util::{self, base64, clock, from_base64, hex, lock, secret, sha256};
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const COOKIE: &str = "rd_session";
/// So long a browser stays signed in after it was last used, and so long if it was asked to remember.
const SHORT: u64 = 12 * 3600;
const LONG: u64 = 30 * 24 * 3600;
const TRIES: u32 = 5;
const LOCKED: u64 = 15 * 60;
const TICKET: Duration = Duration::from_secs(60);

/// The password as it lies on the disk: never itself, only what scrypt makes of it.
#[derive(Serialize, Deserialize)]
struct Record {
    n: u64,
    r: u32,
    p: u32,
    salt: String,
    hash: String,
}

fn scrypted(password: &str, salt: &[u8], n: u64, r: u32, p: u32, len: usize) -> Result<Vec<u8>> {
    if !n.is_power_of_two() || n > 1 << 20 || r > 32 || p > 16 || !(16..=128).contains(&len) {
        bail!("the password file holds odd numbers");
    }
    let how = scrypt::Params::new(n.ilog2() as u8, r, p).ok().context("the password file holds odd numbers")?;
    let mut out = vec![0; len];
    scrypt::scrypt(password.as_bytes(), salt, &how, &mut out).ok().context("scrypt failed")?;
    Ok(out)
}

/// Takes as long for a wrong one as for a right one.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && std::hint::black_box(a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y))) == 0
}

fn is_password(file: &Path, password: &str) -> Result<bool> {
    let r: Record = serde_json::from_slice(&std::fs::read(file)?)?;
    let (salt, hash) = (from_base64(&r.salt).context("no salt")?, from_base64(&r.hash).context("no hash")?);
    Ok(same(&scrypted(password, &salt, r.n, r.r, r.p, hash.len())?, &hash))
}

/// Writes a file only its owner can read, whole or not at all.
pub fn write_private(file: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let tmp = file.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    std::io::Write::write_all(&mut f, data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

pub fn set_password(file: &Path, password: &str) -> Result<()> {
    let salt = &sha256(secret().as_bytes())[..16];
    let (n, r, p) = (1 << 15, 8, 1);
    let hash = scrypted(password, salt, n, r, p, 32)?;
    write_private(file, &serde_json::to_vec(&Record { n, r, p, salt: base64(salt), hash: base64(&hash) })?)
}

/// What is kept of a session: until when it lives, and for how long each use prolongs it. Its name is the hash of what
/// the browser holds, so the file is of no use to anybody who reads it.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Session {
    until: u64,
    each: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Kept {
    /// of the password file these sessions were made with
    password: String,
    sessions: HashMap<String, Session>,
}

#[derive(Default)]
struct Inner {
    kept: Kept,
    fails: u32,
    locked_until: u64,
    tickets: HashMap<String, (Instant, String)>,
    checked: Option<Instant>,
}

pub struct Door {
    password: PathBuf,
    store: Option<PathBuf>,
    inner: Mutex<Inner>,
    one: tokio::sync::Mutex<()>,
    /// how long a wrong password makes wait
    pub pause: Duration,
}

pub enum No {
    Wrong,
    Locked(u64),
}

impl Door {
    pub fn new(password: PathBuf, store: Option<PathBuf>) -> Door {
        let kept = store.as_ref().and_then(|s| serde_json::from_slice::<Kept>(&std::fs::read(s).ok()?).ok()).unwrap_or_default();
        let door = Door { password, store, inner: Mutex::new(Inner { kept, ..Inner::default() }), one: Default::default(), pause: Duration::from_secs(1) };
        door.same_password(&mut lock(&door.inner));
        door
    }

    pub fn has_password(&self) -> bool {
        self.password.exists()
    }

    /// A new password signs everybody out. Looked after at most once a second.
    fn same_password(&self, i: &mut Inner) {
        if i.checked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        i.checked = Some(Instant::now());
        let now = std::fs::read(&self.password).map(|f| hex(&sha256(&f))).unwrap_or_default();
        if i.kept.password != now {
            i.kept = Kept { password: now, sessions: HashMap::new() };
            i.tickets.clear();
            self.keep(i);
        }
    }

    fn keep(&self, i: &mut Inner) {
        i.kept.sessions.retain(|_, s| s.until > clock());
        if let Some(store) = &self.store && let Err(e) = write_private(store, &serde_json::to_vec(&i.kept).expect("plain data")) {
            eprintln!("login: the sessions could not be kept: {e:#}");
        }
    }

    /// Minutes until somebody may try again.
    fn locked(&self) -> Option<u64> {
        let until = lock(&self.inner).locked_until;
        let now = clock();
        (until > now).then(|| (until - now).div_ceil(60))
    }

    /// Gives what the browser has to keep, and for how long.
    pub async fn enter(&self, password: String, remember: bool) -> Result<(String, u64), No> {
        // one after the other, or a hundred guesses sent at once would all be looked at
        let _one = self.one.lock().await;
        if let Some(m) = self.locked() {
            return Err(No::Locked(m));
        }
        let file = self.password.clone();
        let right = tokio::task::spawn_blocking(move || is_password(&file, &password)).await;
        let right = match right {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                eprintln!("login: {e:#}");
                false
            }
            Err(_) => false,
        };
        if !right {
            tokio::time::sleep(self.pause).await;
            let mut i = lock(&self.inner);
            i.fails += 1;
            if i.fails >= TRIES {
                (i.fails, i.locked_until) = (0, clock() + LOCKED);
                return Err(No::Locked(LOCKED / 60));
            }
            return Err(No::Wrong);
        }
        let token = secret();
        let each = if remember { LONG } else { SHORT };
        let mut i = lock(&self.inner);
        self.same_password(&mut i);
        i.fails = 0;
        i.kept.sessions.insert(hex(&sha256(token.as_bytes())), Session { until: clock() + each, each });
        self.keep(&mut i);
        Ok((token, each))
    }

    /// The session behind what a browser sent, if it is a good one. Being used keeps it alive.
    pub fn session(&self, cookies: &str) -> Option<String> {
        let token = cookies.split(';').find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))?;
        let name = hex(&sha256(token.as_bytes()));
        self.alive(&name).then_some(name)
    }

    pub fn alive(&self, name: &str) -> bool {
        let mut i = lock(&self.inner);
        self.same_password(&mut i);
        let now = clock();
        let Some(s) = i.kept.sessions.get_mut(name).filter(|s| s.until > now) else { return false };
        // not written down at every look, only when it makes a difference
        let more = now + s.each > s.until + s.each / 20;
        if more {
            s.until = now + s.each;
            self.keep(&mut i);
        }
        true
    }

    pub fn leave(&self, name: &str) {
        let mut i = lock(&self.inner);
        i.kept.sessions.remove(name);
        i.tickets.retain(|_, t| t.1 != name);
        self.keep(&mut i);
    }

    /// Something a page can show once, where no cookie is sent.
    pub fn ticket(&self, session: &str) -> String {
        let t = secret();
        let mut i = lock(&self.inner);
        i.tickets.retain(|_, t| t.0.elapsed() < TICKET);
        i.tickets.insert(t.clone(), (Instant::now(), session.to_owned()));
        t
    }

    pub fn redeem(&self, ticket: &str) -> Option<String> {
        let (at, session) = lock(&self.inner).tickets.remove(ticket)?;
        (at.elapsed() < TICKET && self.alive(&session)).then_some(session)
    }
}

/// `remote-desktop password`
pub fn ask_for_password(file: &Path, generate: bool) -> Result<()> {
    let first = file.with_file_name("initial-password.txt");
    if generate {
        let word = secret()[..20].to_owned();
        set_password(file, &word)?;
        write_private(&first, format!("{word}\n").as_bytes())?;
        println!("A random password lies in {}", first.display());
        return Ok(());
    }
    let word = quietly("New remote desktop password: ")?;
    if word.chars().count() < 12 {
        bail!("Use at least 12 characters.");
    }
    if quietly("Again: ")? != word {
        bail!("The two are not the same.");
    }
    set_password(file, &word)?;
    let _ = std::fs::remove_file(first);
    println!("The password is changed. Every browser has to sign in again.");
    Ok(())
}

/// Reads a line without showing it.
fn quietly(question: &str) -> Result<String> {
    use std::io::Write as _;
    print!("{question}");
    std::io::stdout().flush()?;
    let mut old = unsafe { std::mem::zeroed::<libc::termios>() };
    let hidden = unsafe {
        libc::tcgetattr(0, &mut old) == 0 && {
            let mut new = old;
            new.c_lflag &= !libc::ECHO;
            libc::tcsetattr(0, libc::TCSAFLUSH, &new) == 0
        }
    };
    let mut line = String::new();
    let got = std::io::stdin().read_line(&mut line);
    if hidden {
        unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &old) };
        println!();
    }
    got?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// The page that asks for the password.
pub fn page(template: &str, head: &str, message: &str) -> String {
    template.replace("<!--head-->", head).replace("<!--message-->", &util::for_html(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rd-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_old_password_still_opens() {
        // written by Python's hashlib.scrypt: "correct horse battery", salt 0..15
        let d = place("old");
        write_private(&d.join("p"), br#"{"n": 32768, "r": 8, "p": 1, "salt": "AAECAwQFBgcICQoLDA0ODw==", "hash": "HASH"}"#).unwrap();
        let text = std::fs::read_to_string(d.join("p")).unwrap().replace("HASH", "xy6UCICz8Vv/P6JqOkkUD4DOmhxN0tXSe6sQAUBxupQ=");
        std::fs::write(d.join("p"), text).unwrap();
        assert!(is_password(&d.join("p"), "correct horse battery").unwrap());
        assert!(!is_password(&d.join("p"), "correct horse batterz").unwrap());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[tokio::test]
    async fn sessions_live_on_and_end() {
        let d = place("sessions");
        let (file, store) = (d.join("password"), d.join("sessions.json"));
        set_password(&file, "a long enough word").unwrap();
        let door = || {
            let mut d = Door::new(file.clone(), Some(store.clone()));
            d.pause = Duration::ZERO;
            d
        };
        let a = door();
        assert!(matches!(a.enter("no".into(), false).await, Err(No::Wrong)));
        let (token, each) = a.enter("a long enough word".into(), false).await.ok().unwrap();
        assert_eq!(each, SHORT);
        let cookie = format!("other=1; rd_session={token}; x=y");
        let s = a.session(&cookie).unwrap();
        assert!(!std::fs::read_to_string(&store).unwrap().contains(&token), "the file holds something that opens the door");
        // the program starts anew: still signed in
        let b = door();
        assert_eq!(b.session(&cookie), Some(s.clone()));
        assert_eq!(b.session("rd_session=nonsense"), None);
        assert_eq!(b.session(""), None);
        // tickets work once
        let t = b.ticket(&s);
        assert_eq!(b.redeem(&t), Some(s.clone()));
        assert_eq!(b.redeem(&t), None);
        // signed out is signed out, for its tickets as well
        let t = b.ticket(&s);
        b.leave(&s);
        assert_eq!(b.session(&cookie), None);
        assert_eq!(b.redeem(&t), None);
        // another password throws everybody out
        let (token, _) = b.enter("a long enough word".into(), true).await.ok().unwrap();
        let cookie = format!("rd_session={token}");
        assert!(b.session(&cookie).is_some());
        set_password(&file, "another long word").unwrap();
        lock(&b.inner).checked = None;
        assert_eq!(b.session(&cookie), None);
        assert_eq!(door().session(&cookie), None);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[tokio::test]
    async fn five_wrong_ones_close_the_door() {
        let d = place("locked");
        set_password(&d.join("password"), "a long enough word").unwrap();
        let mut door = Door::new(d.join("password"), None);
        door.pause = Duration::ZERO;
        // sent all at once, as a machine would
        let all = (0..12).map(|i| door.enter(format!("guess {i}"), false));
        let mut wrong = 0;
        for a in all {
            wrong += matches!(a.await, Err(No::Wrong)) as u32;
        }
        assert_eq!(wrong, 4);
        assert!(matches!(door.enter("a long enough word".into(), false).await, Err(No::Locked(1..=15))));
        lock(&door.inner).locked_until = 0;
        assert!(door.enter("a long enough word".into(), false).await.is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }
}
