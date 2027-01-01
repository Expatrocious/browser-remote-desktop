//! The desktop session this program belongs to: where its window manager listens, and a clock for everybody.

use anyhow::{Context as _, Result, anyhow};
use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Milliseconds since the program began.
pub fn now() -> f64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1e3
}

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// The variables that tell programs where the desktop is.
const ABOUT: [&str; 7] = ["WAYLAND_DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "XCURSOR_THEME", "XCURSOR_SIZE"];

static KNOWN: Mutex<Option<(Instant, HashMap<String, String>)>> = Mutex::new(None);

/// This program starts with the login, before the desktop does, and lives on when the desktop starts anew. So it asks the
/// service manager, where every session writes them, and only trusts its own environment if nobody else knows better.
pub fn about() -> HashMap<String, String> {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, map)) = &*known && t.elapsed() < Duration::from_secs(10) {
        return map.clone();
    }
    let mut map: HashMap<String, String> = ABOUT.iter().filter_map(|k| Some((k.to_string(), std::env::var(k).ok()?))).collect();
    if std::env::var_os("RD_OWN_SESSION").is_none()
        && let Ok(out) = std::process::Command::new("systemctl").args(["--user", "show-environment"]).stdin(std::process::Stdio::null()).output()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some((k, v)) = line.split_once('=') && ABOUT.contains(&k) {
                map.insert(k.to_owned(), unquote(v));
            }
        }
    }
    *known = Some((Instant::now(), map.clone()));
    map
}

/// The desktop did not answer where it should be: ask again the next time.
pub fn forget() {
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The service manager writes odd characters as in a shell: $'a\'b'.
fn unquote(v: &str) -> String {
    match v.strip_prefix("$'").and_then(|v| v.strip_suffix('\'')) {
        Some(inner) => {
            let mut out = String::new();
            let mut it = inner.chars();
            while let Some(c) = it.next() {
                out.push(if c == '\\' { it.next().unwrap_or('\\') } else { c });
            }
            out
        }
        None => v.to_owned(),
    }
}

/// A connection to the window manager.
pub fn wayland() -> Result<wayland_client::Connection> {
    let map = about();
    let name = map.get("WAYLAND_DISPLAY").ok_or_else(|| anyhow!("no desktop is running"))?;
    let path = runtime_dir().join(name);
    let made = UnixStream::connect(&path).with_context(|| format!("no desktop at {}", path.display()))
        .and_then(|s| Ok(wayland_client::Connection::from_socket(s)?));
    if made.is_err() {
        forget();
    }
    made
}

#[cfg(test)]
mod tests {
    #[test]
    fn quotes() {
        assert_eq!(super::unquote("wayland-1"), "wayland-1");
        assert_eq!(super::unquote(r"$'Hyprland \'x\''"), "Hyprland 'x'");
    }
}
