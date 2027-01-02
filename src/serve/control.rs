//! The door for programs on this computer: who is connected, which monitor is shown, pointer and keys. A socket in the
//! session's own folder, so only this user gets to it. It speaks the language of wayvnc's control socket, which this
//! program took the place of: what asked wayvnc (`wayvncctl`) goes on working.

use super::House;
use crate::input::hands::Hands;
use crate::input::keymap;
use crate::input::packet::Act;
use crate::screen::desk::Ask;
use crate::screen::eyes::Monitor;
use crate::session;
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};

pub fn place() -> PathBuf {
    std::env::var_os("RD_CONTROL").map(PathBuf::from).unwrap_or_else(|| session::runtime_dir().join("remote-desktop/wayvnc-ctl.sock"))
}

async fn open(path: &Path) -> Result<UnixListener> {
    if let Some(d) = path.parent() {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
    }
    if UnixStream::connect(path).await.is_ok() {
        bail!("another program answers at {}", path.display());
    }
    let _ = std::fs::remove_file(path);
    Ok(UnixListener::bind(path)?)
}

pub async fn listen(house: Arc<House>) {
    let path = place();
    let mut told = false;
    let door = loop {
        match open(&path).await {
            Ok(d) => break d,
            Err(e) => {
                if !std::mem::replace(&mut told, true) {
                    eprintln!("control: {e:#}");
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }
    };
    loop {
        match door.accept().await {
            Ok((io, _)) => {
                tokio::spawn(talk(house.clone(), io));
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

async fn talk(house: Arc<House>, mut io: UnixStream) {
    let mut heard = Vec::new();
    loop {
        let mut all = serde_json::Deserializer::from_slice(&heard).into_iter::<Value>();
        let mut said = Vec::new();
        while let Some(Ok(q)) = all.next() {
            said.push(q);
        }
        let used = all.byte_offset();
        heard.drain(..used);
        for q in said {
            let mut a = match answer(&house, q["method"].as_str().unwrap_or(""), &q["params"]).await {
                Ok(data) => json!({ "code": 0, "data": data }),
                Err(e) => json!({ "code": 1, "data": { "error": format!("{e:#}") } }),
            };
            if !q["id"].is_null() {
                a["id"] = q["id"].clone();
            }
            if io.write_all(a.to_string().as_bytes()).await.is_err() {
                return;
            }
        }
        if heard.len() > 1 << 20 || !matches!(io.read_buf(&mut heard).await, Ok(1..)) {
            return;
        }
    }
}

const METHODS: [&str; 9] = ["help", "version", "client-list", "client-disconnect", "output-list", "output-set", "output-cycle", "hands", "state"];

async fn answer(house: &Arc<House>, method: &str, p: &Value) -> Result<Value> {
    Ok(match method {
        "help" => json!({ "commands": METHODS, "events": [] }),
        "version" => json!({ "remote-desktop": env!("CARGO_PKG_VERSION") }),
        "client-list" => house.hub.all().iter().filter(|t| t.sees()).map(|t| json!({ "id": t.id.to_string(), "address": "browser", "username": null, "seat": "seat0" })).collect(),
        "client-disconnect" => {
            let id = p["id"].as_str().and_then(|i| i.parse().ok()).or(p["id"].as_u64()).context("which one?")?;
            house.hub.find(id).context("there is no such client")?.over.notify_one();
            Value::Null
        }
        "output-list" => {
            house.monitor().await;
            let s = house.desk.state();
            s.monitors.iter().map(|m| json!({ "name": m.name, "description": m.description, "width": m.logical.0, "height": m.logical.1,
                "captured": Some(&m.name) == s.watching.as_ref(), "power": "UNKNOWN" })).collect()
        }
        "output-set" => {
            let name = p.as_object().into_iter().flatten().find_map(|(_, v)| v.as_str()).context("which one?")?.to_owned();
            // (a monitor that was made a moment ago may not be known here yet)
            for _ in 0..40 {
                if house.desk.state().monitors.iter().any(|m| m.name == name) {
                    house.desk.ask(Ask::Watch(name));
                    return Ok(Value::Null);
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            bail!("there is no monitor {name}")
        }
        "output-cycle" => {
            let s = house.desk.state();
            let i = s.monitors.iter().position(|m| Some(&m.name) == s.watching.as_ref()).unwrap_or(0);
            let next = s.monitors.get((i + 1) % s.monitors.len().max(1)).context("there is no monitor")?;
            house.desk.ask(Ask::Watch(next.name.clone()));
            Value::Null
        }
        "state" => house.about(),
        "hands" => {
            let m = house.monitor().await.context("there is no desktop")?;
            house.hands.aim(Some(m.clone()));
            for step in p["steps"].as_array().context("no steps")? {
                do_step(&house.hands, &m, step).await?;
            }
            Value::Null
        }
        _ => bail!("unknown command: {}", method.chars().take(40).collect::<String>()),
    })
}

/// One thing the hands should do: {"to":[x,y]}, {"press":0}, {"release":0}, {"wheel":[x,y]}, {"key":"ctrl+l"}, {"text":"…"},
/// {"wait":ms}. Places are in units of the desktop, as the window manager tells them.
async fn do_step(hands: &Hands, m: &Monitor, step: &Value) -> Result<()> {
    let (what, v) = step.as_object().and_then(|o| o.iter().next()).context("an empty step")?;
    let two = || Some((v[0].as_f64()?, v[1].as_f64()?));
    let button = || v.as_u64().filter(|b| *b < 5).map(|b| b as u8).context("no such button");
    match &**what {
        "to" => {
            let (x, y) = two().context("where to?")?;
            let of = |v: f64, from: i32, n: i32| ((v - from as f64) / (n as f64).max(1.0) * 65536.0 - 1e-6).ceil().clamp(0.0, 65535.0) as u16;
            hands.now(Some((of(x, m.at.0, m.logical.0), of(y, m.at.1, m.logical.1))), None)?;
        }
        "press" => hands.now(None, Some(Act::Press(button()?, hands.place())))?,
        "release" => hands.now(None, Some(Act::Release(button()?, hands.place())))?,
        "wheel" => {
            let (x, y) = two().context("how far?")?;
            hands.now(None, Some(Act::Wheel(x as i8, y as i8)))?;
        }
        "text" => hands.now(None, Some(Act::Text(v.as_str().unwrap_or("").to_owned())))?,
        "key" => hands.chord(&keymap::keys(v.as_str().unwrap_or("")).with_context(|| format!("unknown key {v}"))?),
        "wait" => tokio::time::sleep(Duration::from_millis(v.as_u64().unwrap_or(0).min(10_000))).await,
        _ => bail!("unknown step {what}"),
    }
    Ok(())
}

/// A line to the running program. (Right after its start it takes a moment until it listens.)
fn reach(path: &std::path::Path) -> std::io::Result<std::os::unix::net::UnixStream> {
    let began = std::time::Instant::now();
    loop {
        match std::os::unix::net::UnixStream::connect(path) {
            Err(_) if began.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(30)),
            r => return r,
        }
    }
}

/// Asks the running program, from another one on this computer.
pub fn ask(method: &str, params: Value) -> Result<Value> {
    use std::io::{Read as _, Write as _};
    let path = place();
    let mut s = reach(&path).with_context(|| format!("the remote desktop is not running (nothing at {})", path.display()))?;
    s.set_read_timeout(Some(Duration::from_secs(60)))?;
    s.write_all(json!({ "method": method, "params": params }).to_string().as_bytes())?;
    let (mut all, mut part) = (Vec::new(), [0u8; 16384]);
    loop {
        let n = s.read(&mut part)?;
        all.extend_from_slice(&part[..n]);
        match serde_json::from_slice::<Value>(&all) {
            Ok(a) if a["code"] == 0 => return Ok(a["data"].clone()),
            Ok(a) => bail!("{}", a["data"]["error"].as_str().unwrap_or("it did not work")),
            Err(_) if n == 0 => bail!("no answer"),
            Err(_) => {}
        }
    }
}
