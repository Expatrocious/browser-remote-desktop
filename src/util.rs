//! Small things that are needed in many places.

use ring::rand::{SecureRandom as _, SystemRandom};
use std::sync::{Mutex, MutexGuard};

/// A part nothing works without, in a thread of its own. Should it ever break, the whole program ends: the service manager
/// starts it anew, and the pages come back by themselves. Half of it living on would show a picture that stands still.
pub fn part(name: &'static str, stack: usize, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new().name(name.into()).stack_size(stack).spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
            eprintln!("{name}: broken, ending");
            std::process::exit(70);
        }
    }).map(|_| ())
}

/// The same for a task that goes on for as long as the program does.
pub fn task(name: &'static str, work: impl Future<Output = ()> + Send + 'static) {
    tokio::spawn(async move {
        if tokio::spawn(work).await.is_err_and(|e| e.is_panic()) {
            eprintln!("{name}: broken, ending");
            std::process::exit(70);
        }
    });
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// The same in letters that may stand in an address, as browsers write the names of keys.
pub fn base64_url(data: &[u8]) -> String {
    base64(data).replace('+', "-").replace('/', "_").trim_end_matches('=').to_owned()
}

/// Reads both alphabets, with or without the signs that fill up the end.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut n, mut bits) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0);
    for b in text.trim().trim_end_matches('=').bytes() {
        let v = match b {
            b'-' => 62,
            b'_' => 63,
            _ => LETTERS.iter().position(|&l| l == b)? as u32,
        };
        n = n << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

/// A word nobody can guess, made of letters and digits that may stand in an address.
pub fn secret() -> String {
    let mut raw = [0u8; 32];
    SystemRandom::new().fill(&mut raw).expect("the system has random numbers");
    base64_url(&raw)
}

pub fn sha256(data: &[u8]) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA256, data).as_ref().to_vec()
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// A lock that does not care whether somebody panicked while holding it: what it guards here is never half done.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Seconds since 1970.
pub fn clock() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What `%41` and `+` stand for in an address. Broken signs stay as they are.
pub fn from_url(text: &str) -> String {
    let (b, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], code) {
            (_, Some(c)) => {
                out.push(c);
                i += 3;
                continue;
            }
            (b'+', _) => out.push(b' '),
            (c, _) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn to_url(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// One value of `a=1&b=2`.
pub fn field(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|p| {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        (from_url(k) == name).then(|| from_url(v))
    })
}

pub fn for_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// A line for whoever started this in a terminal. (If nobody reads any more, as after `| head`, that is no reason to break off.)
pub fn say(line: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stdout(), "{line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_for_bytes() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(a.as_bytes()), b);
            assert_eq!(from_base64(b).unwrap(), a.as_bytes());
        }
        assert_eq!(from_base64("_-8"), from_base64("/+8="));
        assert_eq!(from_base64("a b"), None);
        assert_eq!(from_base64(&secret()).unwrap().len(), 32);
        assert_ne!(secret(), secret());
    }

    #[test]
    fn addresses() {
        assert_eq!(from_url("a%20b+c%C3%A9%zz%4"), "a b cé%zz%4");
        assert_eq!(from_url(&to_url("Привет & co/ä=1")), "Привет & co/ä=1");
        assert_eq!(field("dir=My+Files%2Fa&x", "dir").unwrap(), "My Files/a");
        assert_eq!(field("dir=1&x", "x").unwrap(), "");
        assert_eq!(field("dir=1&x", "y"), None);
    }
}
