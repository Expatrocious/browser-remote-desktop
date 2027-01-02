//! `remote-desktop check`: goes through everything this needs, part by part, and says in plain words what is missing and
//! what to do about it. The pictures take the same way here as for a browser.

use crate::screen::codec::Codec;
use crate::screen::desk::{Ask, Desk, Event};
use crate::serve::{Places, control, desktop, line::Line};
use crate::{input::keymap, session, sound, util::say};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{Event as Told, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle};

struct Registry;

impl Dispatch<WlRegistry, GlobalListContents> for Registry {
    fn event(_: &mut Self, _: &WlRegistry, _: Told, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

/// What the window manager lets programs do.
fn allowed() -> Result<Vec<String>> {
    let (globals, _queue) = registry_queue_init::<Registry>(&session::wayland()?)?;
    Ok(globals.contents().clone_list().into_iter().map(|g| g.interface).collect())
}

/// Takes one picture of the screen and packs it, as for a browser.
fn picture() -> Result<(String, Codec, f64)> {
    let (began, (tell, told)) = (Instant::now(), mpsc::channel());
    let desk = Desk::start(std::env::var("RD_MONITOR").ok(), |_| {})?;
    let out = Box::new(move |e| drop(tell.send(e)));
    desk.ask(Ask::Join { id: 1, codec: Codec::H264, line: Arc::new(Mutex::new(Line::new(None))), mark: Arc::default(), out });
    let mut film = None;
    while let Some(left) = Duration::from_secs(8).checked_sub(began.elapsed()) {
        match told.recv_timeout(left) {
            Ok(Event::Screen { monitor, codec }) => film = Some((format!("{}, {} × {}", monitor.name, monitor.size.0, monitor.size.1), codec)),
            Ok(Event::Picture(..)) => {
                let (name, codec) = film.ok_or_else(|| anyhow!("a picture of nothing"))?;
                return Ok((name, codec, began.elapsed().as_secs_f64() * 1e3));
            }
            Ok(Event::Trouble(why)) => bail!(why),
            Err(_) => break,
        }
    }
    bail!("the screen gives no picture")
}

/// Whether the page answers, and not something else at its port.
fn page(port: u16) -> Result<()> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).map_err(|_| anyhow!("does not run"))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(s, "GET /session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")?;
    let mut said = String::new();
    s.take(4096).read_to_string(&mut said)?;
    match said.split(' ').nth(1) {
        Some("401" | "204") => Ok(()),
        _ => bail!("another program answers at port {port}"),
    }
}

/// The address others reach this under, and whether anybody at all can.
fn published(port: u16) -> Option<(String, bool)> {
    let out = Command::new("tailscale").args(["serve", "status", "--json"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    address(&serde_json::from_slice(&out.stdout).ok()?, port)
}

fn address(served: &Value, port: u16) -> Option<(String, bool)> {
    let ours = |h: &Value| h["Handlers"]["/"]["Proxy"].as_str().is_some_and(|p| p.trim_end_matches('/').ends_with(&format!(":{port}")));
    let (name, _) = served["Web"].as_object()?.iter().find(|(_, h)| ours(h))?;
    Some((format!("https://{}", name.strip_suffix(":443").unwrap_or(name)), served["AllowFunnel"][name] == true))
}

/// The service answers, on this computer and as a page: what an installer waits for.
pub fn answers() -> Result<(Value, u16)> {
    let s = control::ask("state", Value::Null)?;
    let port = s["port"].as_u64().unwrap_or(0) as u16;
    page(port)?;
    Ok((s, port))
}

pub fn run() -> Result<()> {
    let mut bad = false;
    let mut say = |sign: char, what: &str, words: String| {
        bad |= sign == '✗';
        say(&format!("{sign} {what:<16} {words}"));
    };
    let state = answers();
    match &state {
        Ok((s, port)) => say('✓', "Service", format!("version {} at http://127.0.0.1:{port}", s["version"].as_str().unwrap_or("?"))),
        Err(e) => say('✗', "Service", format!("{e}. Start it: systemctl --user start remote-desktop")),
    }
    let port = state.as_ref().map_or_else(|_| Places::usual().port, |s| s.1);
    match allowed() {
        Err(e) => say('–', "Desktop", format!("{e:#}; it is found as soon as there is one")),
        Ok(may) => {
            match picture() {
                Ok((name, codec, ms)) => {
                    say('✓', "Screen", format!("{name}, the first picture after {ms:.0} ms"));
                    match codec {
                        Codec::Jpeg => say('–', "Video", "plain pictures instead (they need more bytes): is your graphics driver's VA-API part installed?".into()),
                        _ => say('✓', "Video", "made by the graphics chip".into()),
                    }
                }
                Err(e) => say('✗', "Screen", format!("{e:#}")),
            }
            let has = |names: &[&str]| names.iter().all(|n| may.iter().any(|m| m == n));
            match keymap::Keymap::ours() {
                _ if !has(&["zwlr_virtual_pointer_manager_v1", "zwp_virtual_keyboard_manager_v1"]) => say('✗', "Mouse and keys", "this window manager lets no program move the pointer or type".into()),
                Err(e) => say('✗', "Mouse and keys", format!("{e:#}")),
                Ok(_) => say('✓', "Mouse and keys", "ready".into()),
            }
            match has(&["ext_data_control_manager_v1"]) {
                true => say('✓', "Clipboard", "ready".into()),
                false => say('–', "Clipboard", "this window manager does not share it".into()),
            }
            let windows = tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(desktop::overview());
            match windows["available"] == true {
                true => say('✓', "All windows", "ready".into()),
                false => say('–', "All windows", "needs Hyprland and Quickshell (qs)".into()),
            }
        }
    }
    match sound::ready() {
        Ok(()) => say('✓', "Sound", "ready".into()),
        Err(e) => say('–', "Sound", format!("{e:#}")),
    }
    match published(port) {
        Some((at, false)) => say('✓', "From elsewhere", format!("{at} (devices signed in to your Tailscale)")),
        Some((at, true)) => say('✓', "From elsewhere", format!("{at} (anybody who has the password)")),
        None => say('–', "From elsewhere", "only this computer; let your phone in: remote-desktop publish private".into()),
    }
    if let Ok((s, _)) = &state {
        match s["direct"].as_u64() {
            Some(p) => say('✓', "Direct line", format!("open (UDP {p})")),
            None => say('–', "Direct line", "none, pages use the ordinary one. It needs Tailscale with HTTPS certificates, and: sudo tailscale set --operator=$USER".into()),
        }
    }
    if bad {
        bail!("\nNot everything is there.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn who_gets_in() {
        let at = |proxy: &str| json!({ "Handlers": { "/": { "Proxy": proxy } } });
        let served = json!({ "Web": { "pc.some.ts.net:8443": at("http://127.0.0.1:2283"), "pc.some.ts.net:443": at("http://127.0.0.1:6080") } });
        assert_eq!(address(&served, 6080), Some(("https://pc.some.ts.net".into(), false)));
        assert_eq!(address(&served, 2283), Some(("https://pc.some.ts.net:8443".into(), false)));
        assert_eq!(address(&served, 6081), None);
        let mut open = served;
        open["AllowFunnel"] = json!({ "pc.some.ts.net:443": true });
        assert_eq!(address(&open, 6080), Some(("https://pc.some.ts.net".into(), true)));
        assert_eq!(address(&json!({}), 6080), None);
    }
}
