//! Who may come in: the password, devices that recognize their owner (passkey.rs), the sessions of those who are in, and
//! tickets that carry a session over to the second connection of a page.

use super::passkey::{self, Key};
use crate::util::{self, base64, base64_url, clock, from_base64, hex, lock, say, secret, sha256};
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
/// So long a device may take to answer a question, and so many of them are open at once (anybody may ask for one).
const ANSWER: Duration = Duration::from_secs(600);
const QUESTIONS: usize = 200;
/// So many devices at most.
const KEYS: usize = 40;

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
#[derive(Serialize, Deserialize)]
struct Session {
    until: u64,
    each: u64,
    /// the device it is open on, if that is known
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct Kept {
    /// of the password file these sessions were made with
    password: String,
    sessions: HashMap<String, Session>,
    /// devices that recognize their owner, by what each calls its key
    #[serde(default)]
    keys: HashMap<String, Key>,
}

#[derive(Default)]
struct Inner {
    kept: Kept,
    fails: u32,
    locked_until: u64,
    tickets: HashMap<String, (Instant, String)>,
    /// for devices to sign, each once: when it was asked, and by whom if they are in already
    questions: HashMap<String, (Instant, Option<String>)>,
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

    /// A new password signs everybody out, and every device has to be added again. Looked after at most once a second.
    fn same_password(&self, i: &mut Inner) {
        if i.checked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        i.checked = Some(Instant::now());
        let now = std::fs::read(&self.password).map(|f| hex(&sha256(&f))).unwrap_or_default();
        if i.kept.password != now {
            i.kept = Kept { password: now, ..Kept::default() };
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
        let mut i = lock(&self.inner);
        self.same_password(&mut i);
        i.fails = 0;
        Ok(self.let_in(&mut i, remember, None))
    }

    fn let_in(&self, i: &mut Inner, remember: bool, key: Option<String>) -> (String, u64) {
        let (token, each) = (secret(), if remember { LONG } else { SHORT });
        i.kept.sessions.insert(hex(&sha256(token.as_bytes())), Session { until: clock() + each, each, key });
        self.keep(i);
        (token, each)
    }

    /// Something for a device to sign. `session`: of somebody who is in already, and may add a device with it.
    pub fn question(&self, session: Option<String>) -> String {
        let (q, mut i) = (secret(), lock(&self.inner));
        i.questions.retain(|_, q| q.0.elapsed() < ANSWER);
        if i.questions.len() >= QUESTIONS && let Some(oldest) = i.questions.iter().min_by_key(|q| q.1.0).map(|q| q.0.clone()) {
            i.questions.remove(&oldest);
        }
        i.questions.insert(q.clone(), (Instant::now(), session));
        q
    }

    /// Was this asked here, a moment ago, by the same one? Nothing is asked twice.
    fn asked(i: &mut Inner, question: &str, session: Option<&str>) -> Result<()> {
        let fine = i.questions.remove(question).is_some_and(|(at, by)| at.elapsed() < ANSWER && by.as_deref() == session);
        if fine { Ok(()) } else { bail!("that took too long") }
    }

    /// From now on this device lets its owner in. (What it says comes from our own page, and from somebody who is in.) `instead`:
    /// the key it had before, which counts no more.
    pub fn add_key(&self, session: &str, v: &Value, origin: &str) -> Result<()> {
        let (id, client, data, public) = (part(v, "id")?, part(v, "client")?, part(v, "data")?, part(v, "public")?);
        let question = passkey::question(&client, "webauthn.create", origin)?;
        let name = v["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect();
        let key = Key::new(&id, &data, &public, origin, name, clock())?;
        let mut i = lock(&self.inner);
        self.same_password(&mut i);
        Self::asked(&mut i, &question, Some(session))?;
        if i.kept.keys.len() >= KEYS {
            bail!("there are too many devices already");
        }
        let (id, old) = (base64_url(&id), v["instead"].as_str().unwrap_or("").to_owned());
        i.kept.keys.remove(&old);
        i.kept.keys.insert(id.clone(), key);
        for (name, s) in &mut i.kept.sessions {
            if name == session || s.key.as_ref() == Some(&old) {
                s.key = Some(id.clone());
            }
        }
        self.keep(&mut i);
        Ok(())
    }

    /// Lets somebody in whom their device recognized. None: that device is not known here (any more).
    pub fn enter_by_key(&self, v: &Value, origin: &str) -> Result<Option<(String, u64)>> {
        let (id, client, data, signature) = (part(v, "id")?, part(v, "client")?, part(v, "data")?, part(v, "signature")?);
        let question = passkey::question(&client, "webauthn.get", origin)?;
        let mut i = lock(&self.inner);
        self.same_password(&mut i);
        Self::asked(&mut i, &question, None)?;
        let id = base64_url(&id);
        let Some(key) = i.kept.keys.get_mut(&id) else { return Ok(None) };
        key.signed(&client, &data, &signature, origin)?;
        Ok(Some(self.let_in(&mut i, v["remember"] == true, Some(id))))
    }

    /// The devices that let their owner in, the newest first.
    pub fn keys(&self) -> Vec<(String, Key)> {
        let mut i = lock(&self.inner);
        self.same_password(&mut i);
        let mut all: Vec<_> = i.kept.keys.iter().map(|(id, k)| (id.clone(), k.clone())).collect();
        all.sort_by_key(|k| std::cmp::Reverse(k.1.since));
        all
    }

    /// This device lets nobody in any more. `own`: that is the very one that asks, which only wants to go on with the password.
    /// Any other may be lost: so whoever is in with it is out, and whoever is in with the password alone (that may be the
    /// same device). Gives the sessions that ended.
    pub fn drop_key(&self, session: &str, id: &str, own: bool) -> Vec<String> {
        let mut i = lock(&self.inner);
        let kept = &mut i.kept;
        if kept.keys.remove(id).is_none() {
            return Vec::new();
        }
        let known = |s: &Session| s.key.as_ref().is_some_and(|k| kept.keys.contains_key(k));
        let out: Vec<String> = kept.sessions.iter().filter(|(name, s)| !own && *name != session && !known(s)).map(|s| s.0.clone()).collect();
        kept.sessions.retain(|name, _| !out.contains(name));
        i.tickets.retain(|_, t| !out.contains(&t.1));
        self.keep(&mut i);
        out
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

fn part(v: &Value, name: &str) -> Result<Vec<u8>> {
    v[name].as_str().and_then(from_base64).with_context(|| format!("{name} is missing"))
}

/// `remote-desktop password`
pub fn ask_for_password(file: &Path, generate: bool) -> Result<()> {
    let first = file.with_file_name("initial-password.txt");
    if generate {
        let word = secret()[..20].to_owned();
        set_password(file, &word)?;
        write_private(&first, format!("{word}\n").as_bytes())?;
        say(&format!("A random password lies in {}", first.display()));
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
    say("The password is changed. Every browser has to sign in again, and Face ID has to be turned on again.");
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
        say("");
    }
    got?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// The page that asks for the password, or for a face if there is a device that knows one.
pub fn page(template: &str, head: &str, message: &str, keys: bool) -> String {
    template.replace("<!--head-->", head).replace("<!--message-->", &util::for_html(message)).replace("<!--keys-->", if keys { "1" } else { "" })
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
    async fn a_face_opens_the_door() {
        use crate::serve::passkey::tests::{PAGE, Phone};
        let d = place("face");
        let (file, store) = (d.join("password"), d.join("sessions.json"));
        set_password(&file, "a long enough word").unwrap();
        let door = Door::new(file.clone(), Some(store.clone()));
        let (token, _) = door.enter("a long enough word".into(), false).await.ok().unwrap();
        let s = door.session(&format!("rd_session={token}")).unwrap();
        let mut p = Phone::new();
        assert!(door.enter_by_key(&p.enters(&door.question(None)), PAGE).unwrap().is_none(), "nobody knows it yet");
        // only who is in can add a device, and only with a question of their own
        assert!(door.add_key(&s, &p.joins(&door.question(None)), PAGE).is_err());
        assert!(door.add_key(&s, &p.joins(&door.question(Some("another".into()))), PAGE).is_err());
        assert!(door.add_key(&s, &p.joins("made up"), PAGE).is_err());
        assert!(door.add_key(&s, &p.joins(&door.question(Some(s.clone()))), "https://evil.example").is_err());
        assert!(door.keys().is_empty());
        door.add_key(&s, &p.joins(&door.question(Some(s.clone()))), PAGE).unwrap();
        assert_eq!(door.keys()[0].1.name, "iPhone");
        // it lets in, for as long as was asked, and each answer once
        let q = door.question(None);
        let answer = p.enters(&q);
        let (token, each) = door.enter_by_key(&answer, PAGE).unwrap().unwrap();
        assert_eq!(each, SHORT);
        assert!(door.session(&format!("rd_session={token}")).is_some());
        assert!(door.enter_by_key(&answer, PAGE).is_err(), "said twice");
        let mut stay = p.enters(&door.question(None));
        stay["remember"] = true.into();
        assert_eq!(door.enter_by_key(&stay, PAGE).unwrap().unwrap().1, LONG);
        // somebody else's device, another page, another address, nobody recognized, a changed answer
        let other = Phone::new();
        assert!(door.enter_by_key(&other.enters(&door.question(None)), PAGE).is_err(), "the same name and another key");
        let refused = |p: &Phone| door.enter_by_key(&p.enters(&door.question(None)), PAGE).is_err();
        p.origin = "https://evil.example".into();
        assert!(refused(&p));
        (p.origin, p.place) = (PAGE.into(), "evil.example".into());
        assert!(refused(&p));
        (p.place, p.flags) = ("pc.example.ts.net".into(), 1);
        assert!(refused(&p), "touched by somebody, recognized nobody");
        p.flags = 1 | 4;
        // the same name, but another page there; and somebody without a browser says that this is the right one
        p.origin = format!("{PAGE}:8443");
        assert!(door.enter_by_key(&p.enters(&door.question(None)), &p.origin).is_err());
        p.origin = PAGE.into();
        let mut wrong = p.enters(&door.question(None));
        wrong["data"] = p.enters("x")["data"].clone();
        wrong["client"] = p.enters(&door.question(None))["client"].clone();
        assert!(door.enter_by_key(&wrong, PAGE).is_err(), "a signature for something else");
        assert!(door.enter_by_key(&p.enters(&door.question(Some(s.clone()))), PAGE).is_err(), "a question that was for adding");
        // a device that counts does not go back
        p.count = 5;
        assert!(!refused(&p));
        assert!(refused(&p));
        p.count = 6;
        assert!(!refused(&p));
        // wrong passwords of others don't keep it out; the program starting anew neither
        lock(&door.inner).locked_until = clock() + 900;
        let door = Door::new(file.clone(), Some(store.clone()));
        p.count = 7;
        assert!(door.enter_by_key(&p.enters(&door.question(None)), PAGE).unwrap().is_some());
        // never more than so many open questions
        let first = door.question(None);
        (0..QUESTIONS).for_each(|_| drop(door.question(None)));
        assert_eq!(lock(&door.inner).questions.len(), QUESTIONS);
        p.count = 8;
        assert!(door.enter_by_key(&p.enters(&first), PAGE).is_err());
        // away with it; and another password throws every device out
        assert!(door.drop_key("", &base64_url(&p.id), true).is_empty());
        assert!(door.enter_by_key(&p.enters(&door.question(None)), PAGE).unwrap().is_none());
        let (token, _) = door.enter("a long enough word".into(), false).await.ok().unwrap();
        let s = door.session(&format!("rd_session={token}")).unwrap();
        door.add_key(&s, &p.joins(&door.question(Some(s.clone()))), PAGE).unwrap();
        assert_eq!(door.keys().len(), 1);
        set_password(&file, "another long word").unwrap();
        lock(&door.inner).checked = None;
        assert!(door.keys().is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[tokio::test]
    async fn a_lost_device_is_out() {
        use crate::serve::passkey::tests::{PAGE, Phone};
        let dir = place("lost");
        set_password(&dir.join("password"), "a long enough word").unwrap();
        let door = Door::new(dir.join("password"), None);
        // (each browser by what it holds)
        let session = |token: &str| door.session(&format!("rd_session={token}"));
        let by_password = async || door.enter("a long enough word".into(), true).await.ok().unwrap().0;
        let by_face = |p: &Phone| door.enter_by_key(&p.enters(&door.question(None)), PAGE).unwrap().unwrap().0;
        let add = |token: &str, p: &Phone, instead: &str| {
            let s = session(token).unwrap();
            let mut v = p.joins(&door.question(Some(s.clone())));
            v["instead"] = instead.into();
            door.add_key(&s, &v, PAGE).unwrap();
        };
        let device = |n: u8| { let mut p = Phone::new(); p.id = vec![n; 20]; p };
        let name = |p: &Phone| base64_url(&p.id);
        // a phone and a laptop, each where the password was used and once more with its key, and a browser without a key
        let (phone, laptop) = (device(1), device(2));
        let (phone1, laptop1, third) = (by_password().await, by_password().await, by_password().await);
        add(&phone1, &phone, "");
        add(&laptop1, &laptop, "");
        let (phone2, laptop2) = (by_face(&phone), by_face(&laptop));
        let ticket = door.ticket(&session(&phone1).unwrap());
        // the phone is lost, and the laptop takes it off the list
        assert_eq!(door.drop_key(&session(&laptop2).unwrap(), &name(&phone), false).len(), 3);
        assert!([&phone1, &phone2, &third].iter().all(|t| session(t).is_none()) && door.redeem(&ticket).is_none());
        assert!([&laptop1, &laptop2].iter().all(|t| session(t).is_some()));
        // another key in the place of the one before: nobody has to go, and it is still the same device
        let third = by_password().await;
        let new = device(3);
        add(&laptop1, &new, &name(&laptop));
        assert_eq!(door.keys().iter().map(|k| k.0.clone()).collect::<Vec<_>>(), [name(&new)]);
        // turned off where it belongs: everybody stays
        assert!(door.drop_key(&session(&laptop2).unwrap(), &name(&new), true).is_empty());
        assert!(door.keys().is_empty() && [&laptop1, &laptop2, &third].iter().all(|t| session(t).is_some()));
        // what is not on the list throws nobody out
        assert!(door.drop_key(&session(&laptop1).unwrap(), "nobody", false).is_empty());
        assert!(session(&third).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_was_kept_before_there_were_devices_still_counts() {
        let k: Kept = serde_json::from_str(r#"{"password":"x","sessions":{"a":{"until":9,"each":5}}}"#).unwrap();
        assert!(k.keys.is_empty() && k.sessions.len() == 1);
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
