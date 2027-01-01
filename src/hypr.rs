//! Asking Hyprland directly, without starting a program for every question. On another window manager there is simply no
//! answer, and everything that needs one is left out.

use crate::session;
use anyhow::{Context as _, Result};
use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

fn socket(name: &str) -> Result<std::path::PathBuf> {
    let about = session::about();
    let which = about.get("HYPRLAND_INSTANCE_SIGNATURE").context("Hyprland is not running")?;
    Ok(session::runtime_dir().join("hypr").join(which).join(name))
}

pub async fn say(words: &str) -> Result<String> {
    let path = socket(".socket.sock")?;
    let talk = async {
        let mut s = tokio::net::UnixStream::connect(path).await?;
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

/// The number behind a setting.
pub async fn number(option: &str) -> Option<f64> {
    let v = ask(&format!("getoption {option}")).await.ok()?;
    v["float"].as_f64().or(v["int"].as_f64())
}

/// What happens on the desktop, line by line ("activewindowv2>>…"). Ends when the desktop does.
pub async fn events(mut tell: impl FnMut(&str, &str)) -> Result<()> {
    use tokio::io::AsyncBufReadExt as _;
    let s = tokio::net::UnixStream::connect(socket(".socket2.sock")?).await?;
    let mut lines = tokio::io::BufReader::new(s).lines();
    while let Some(l) = lines.next_line().await? {
        if let Some((what, of)) = l.split_once(">>") {
            tell(what, of);
        }
    }
    Ok(())
}
