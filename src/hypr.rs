//! Asking Hyprland directly, without starting a program for every question. On another window manager there is simply no
//! answer, and everything that needs one is left out.

use crate::session;
use crate::util::lock;
use anyhow::{Context as _, Result, bail};
use serde_json::Value;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Where Hyprland listened the last time. (Finding out takes a program and ten milliseconds.)
static KNOWN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Opens one of Hyprland's sockets; looks for it anew if nobody is there any more.
fn socket(name: &str) -> Result<UnixStream> {
    let known = lock(&KNOWN).clone();
    if let Some(s) = known.and_then(|k| UnixStream::connect(k.join(name)).ok()) {
        return Ok(s);
    }
    session::forget();
    let about = session::about();
    let which = about.get("HYPRLAND_INSTANCE_SIGNATURE").context("Hyprland is not running")?;
    let folder = session::runtime_dir().join("hypr").join(which);
    let s = UnixStream::connect(folder.join(name))?;
    *lock(&KNOWN) = Some(folder);
    Ok(s)
}

fn socket_async(name: &str) -> Result<tokio::net::UnixStream> {
    let s = socket(name)?;
    s.set_nonblocking(true)?;
    Ok(tokio::net::UnixStream::from_std(s)?)
}

pub async fn say(words: &str) -> Result<String> {
    let mut s = socket_async(".socket.sock")?;
    let talk = async {
        s.write_all(words.as_bytes()).await?;
        let mut all = Vec::new();
        s.read_to_end(&mut all).await?;
        Ok::<_, std::io::Error>(String::from_utf8_lossy(&all).into_owned())
    };
    Ok(tokio::time::timeout(Duration::from_secs(2), talk).await??)
}

pub async fn ask(what: &str) -> Result<Value> {
    Ok(serde_json::from_str(&say(&format!("j/{what}")).await?)?)
}

/// The same for a moment in which nothing else may come in between. Takes a millisecond or two; gives up after 60.
pub fn ask_now(words: &str) -> Result<String> {
    use std::io::{Read as _, Write as _};
    let mut s = socket(".socket.sock")?;
    s.set_read_timeout(Some(Duration::from_millis(60)))?;
    s.write_all(words.as_bytes())?;
    let mut all = Vec::new();
    s.read_to_end(&mut all)?;
    Ok(String::from_utf8_lossy(&all).into_owned())
}

/// Carries out a command, in whichever language this Hyprland's settings are written: Lua, or the one before.
pub async fn dispatch(lua: &str, old: &str) -> Result<()> {
    for words in [lua, old] {
        if say(&format!("dispatch {words}")).await?.trim() == "ok" {
            return Ok(());
        }
    }
    bail!("the window manager did not do it")
}

/// What happens on the desktop, line by line ("activewindowv2>>…"). Ends when the desktop does.
pub async fn events(mut tell: impl FnMut(&str, &str)) -> Result<()> {
    use tokio::io::AsyncBufReadExt as _;
    let s = socket_async(".socket2.sock")?;
    let mut lines = tokio::io::BufReader::new(s).lines();
    while let Some(l) = lines.next_line().await? {
        if let Some((what, of)) = l.split_once(">>") {
            tell(what, of);
        }
    }
    Ok(())
}
