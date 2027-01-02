//! What the page can ask of the desktop besides its picture: monitors, the privacy screen, all windows at once.

use crate::hypr;
use crate::input::keymap;
use crate::screen::desk::State;
use crate::screen::eyes::Monitor;
use crate::session;
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Runs a helper program where the desktop is. Its output, whatever it ends with.
async fn run(program: &Path, args: &[&str], seconds: u64, extra: &[(&str, &str)]) -> Result<(bool, String)> {
    let mut c = tokio::process::Command::new(program);
    c.args(args).envs(session::about()).envs(extra.iter().copied()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(seconds), c.spawn()?.wait_with_output()).await.context("it took too long")??;
    Ok((out.status.success(), String::from_utf8_lossy(&out.stdout).trim().to_owned()))
}

fn runs(p: &Path) -> bool {
    p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn from_env(name: &str, usual: impl FnOnce() -> PathBuf) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(usual)
}

fn json_file(p: &Path) -> Value {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// With the privacy screen on, the real monitors show a cover. What can be looked at then is a private copy of each.
pub const COPY: &str = "PRIVACY-";

/// The monitors to choose from, in the order they stand on the desk.
pub async fn monitors(s: &State) -> Value {
    let private = privacy_on();
    let mut all: Vec<_> = s.monitors.iter().filter(|m| m.name.starts_with(COPY) == private).collect();
    let place = |name: &str| s.monitors.iter().find(|m| m.name == name).map_or((i32::MAX, 0), |m| m.at);
    all.sort_by_key(|m| place(m.name.strip_prefix(COPY).unwrap_or(&m.name)));
    let all: Vec<Value> = all.iter().map(|m| {
        let label = m.name.strip_prefix(COPY).unwrap_or(&m.name);
        let what = if private { format!("Private copy of {label}") } else { m.description.clone() };
        json!({ "name": m.name, "label": label, "description": what, "w": m.size.0, "h": m.size.1 })
    }).collect();
    json!({ "k": "monitors", "all": all, "now": s.watching, "privacy": private })
}

fn privacy_program() -> PathBuf {
    from_env("RD_PRIVACY", || session::home().join(".local/bin/privacy-mode"))
}

fn privacy_state() -> Value {
    json_file(&from_env("RD_PRIVACY_STATE", || session::runtime_dir().join("privacy-mode/state.json")))
}

pub fn privacy_on() -> bool {
    privacy_state()["on"].as_bool().unwrap_or(false)
}

pub fn privacy() -> Value {
    let s = privacy_state();
    let on = s["on"].as_bool().unwrap_or(false);
    let usual = || json_file(&from_env("RD_PRIVACY_CONFIG", || session::home().join(".config/screensaver/config.json")))["privacy"]["keep"].as_bool().unwrap_or(false);
    json!({ "k": "privacy", "available": runs(&privacy_program()), "on": on, "keep": if on { s["keep"].as_bool().unwrap_or(false) } else { usual() } })
}

/// Turns the privacy screen on or off. Kept on, it stays when everybody has disconnected.
pub async fn set_privacy(action: &str) -> Result<()> {
    let args: &[&str] = match action {
        "on" => &["on", "--keep"],
        "on-timed" => &["on"],
        "off" => &["off", "--lock"],            // lifts the cover but leaves the screen locked
        "off-unlocked" => &["off"],
        "keep-on" => &["keep", "on"],
        "keep-off" => &["keep", "off"],
        _ => bail!("unknown action"),
    };
    let p = privacy_program();
    if !runs(&p) {
        bail!("the privacy screen is not installed");
    }
    let (fine, said) = run(&p, args, 45, &[]).await?;
    if !fine {
        let said: String = said.chars().take(200).collect();
        bail!("{}", if said.is_empty() { "the privacy screen did not work".into() } else { said });
    }
    Ok(())
}

/// Who shows all windows at once here. A desktop with an overview of its own brings a program that speaks for it: it is
/// called with "open", "close" or "state", and "state" prints open or closed. Otherwise ours does it, with Quickshell.
enum Overview {
    Own(PathBuf),
    Ours(PathBuf),
}

fn quickshell() -> PathBuf {
    from_env("RD_QS", || PathBuf::from("qs"))
}

/// Ours lies in this program. Quickshell wants a file.
fn ours() -> Result<PathBuf> {
    const QML: &str = include_str!("../../overview/shell.qml");
    let dir = session::runtime_dir().join("remote-desktop/overview");
    let file = dir.join("shell.qml");
    if !std::fs::read_to_string(&file).is_ok_and(|s| s == QML) {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&file, QML)?;
    }
    Ok(file)
}

async fn who_shows_windows() -> Option<(Overview, bool)> {
    let own = from_env("RD_OVERVIEW", || session::home().join(".config/remote-desktop/overview"));
    if runs(&own) && let Ok((true, said)) = run(&own, &["state"], 3, &[]).await && ["open", "closed"].contains(&&*said) {
        return Some((Overview::Own(own), said == "open"));
    }
    let qml = match std::env::var_os("RD_OVERVIEW_QML") {
        Some(p) => PathBuf::from(p),
        None => ours().ok()?,
    };
    let (_, said) = run(&quickshell(), &["list", "--json", "-p", qml.to_str()?], 3, &[]).await.ok()?;
    let open = serde_json::from_str::<Value>(&said).is_ok_and(|v| v.as_array().is_some_and(|a| !a.is_empty()));
    Some((Overview::Ours(qml), open))
}

pub async fn overview() -> Value {
    let who = who_shows_windows().await;
    json!({ "k": "overview", "available": who.is_some(), "open": who.is_some_and(|w| w.1) })
}

/// Opens or closes it. Comes back when that is done.
pub async fn set_overview(open: bool) -> Result<()> {
    let (who, is) = who_shows_windows().await.context("nothing here can show all windows")?;
    if is == open {
        return Ok(());
    }
    match &who {
        Overview::Own(p) => {
            run(p, &[if open { "open" } else { "close" }], 5, &[]).await?;
        }
        Overview::Ours(qml) if open => {
            let args = ["-f", quickshell().to_str().unwrap_or("qs"), "-p", qml.to_str().context("an odd path")?].map(str::to_owned);
            // tiles as big as the screen allows: they are for fingers
            tokio::process::Command::new("setsid").args(args).envs(session::about()).env("SHOW_ALL_WINDOWS_TOUCH", "1")
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await?;
        }
        Overview::Ours(qml) => {
            run(&quickshell(), &["kill", "-p", qml.to_str().context("an odd path")?], 3, &[]).await?;
        }
    }
    for _ in 0..30 {
        if who_shows_windows().await.is_some_and(|w| w.1 == open) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!("it did not answer")
}

/// Every shortcut of the desktop that says what it is for, with the keys it needs.
pub async fn shortcuts() -> Value {
    let all = hypr::ask("binds").await.unwrap_or_default();
    json!({ "k": "shortcuts", "all": named(&all) })
}

fn named(binds: &Value) -> Vec<(String, Vec<u16>)> {
    let mut all: Vec<(String, Vec<u16>)> = Vec::new();
    for b in binds.as_array().into_iter().flatten() {
        let (name, mask) = (b["description"].as_str().unwrap_or("").trim(), b["modmask"].as_u64().unwrap_or(0));
        // (those of a mouse, those that act when a key is let go, and those of a mode nobody is in are of no use here)
        if name.is_empty() || b["mouse"] == true || b["release"] == true || b["submap"].as_str().is_some_and(|s| !s.is_empty()) {
            continue;
        }
        let key = match b["keycode"].as_u64() {
            Some(c @ 9..=255) => vec![c as u16 - 8],
            _ => match b["key"].as_str().filter(|k| !k.contains('+')).and_then(keymap::keys) {
                Some(k) if k.len() == 1 => k,
                _ => continue,
            },
        };
        let held = [(64, 125), (4, 29), (8, 56), (1, 42)].into_iter().filter(|(bit, _)| mask & bit != 0).map(|(_, k)| k);
        let keys: Vec<u16> = held.chain(key).collect();
        if !all.iter().any(|(_, k)| *k == keys) {
            all.push((name.to_owned(), keys));
        }
    }
    all
}

/// Goes to the next workspace of this monitor, or to the one before. After the last one comes the first again. (Turning the
/// wheel with Super held would do the same, but Hyprland overhears that for a while after everything that was scrolled.)
pub async fn space(by: i64, watching: Option<&str>) -> Result<Value> {
    let (all, monitors) = tokio::try_join!(hypr::ask("workspaces"), hypr::ask("monitors"))?;
    let m = monitors.as_array().into_iter().flatten().find(|m| m["name"].as_str() == watching).context("no such monitor")?;
    let (names, at) = spaces(&all, watching, m["activeWorkspace"]["id"].as_i64().context("no workspace")?);
    let to = (at + by).rem_euclid(names.len() as i64) as usize;
    if names.len() > 1 {
        let to = &names[to];
        // (names are the user's own: nothing of them may end the text it stands in)
        let which = if to.0 > 0 { to.0.to_string() } else { format!("name:{}", to.1.replace(['"', '\\', '\n'], "")) };
        hypr::dispatch(&format!("hl.dsp.focus({{ workspace = \"{which}\" }})"), &format!("workspace {which}")).await?;
    }
    Ok(json!({ "k": "answer", "name": names[to].1, "of": names.len() }))
}

/// The workspaces of a monitor in their order, and which of them this one is.
fn spaces(all: &Value, monitor: Option<&str>, now: i64) -> (Vec<(i64, String)>, i64) {
    let mut names: Vec<(i64, String)> = all.as_array().into_iter().flatten()
        .filter(|w| w["monitor"].as_str() == monitor && w["type"] != "special" && !w["name"].as_str().unwrap_or("").starts_with("special"))
        .filter_map(|w| Some((w["id"].as_i64()?, w["name"].as_str()?.to_owned()))).collect();
    if !names.iter().any(|n| n.0 == now) {
        names.push((now, now.to_string()));
    }
    // (those with a name of their own have negative numbers, and come last)
    names.sort_by_key(|n| (n.0 < 0, n.0.abs()));
    let at = names.iter().position(|n| n.0 == now).expect("it is in there") as i64;
    (names, at)
}

/// Where the pointer is on this monitor, in parts of 65535.
pub async fn pointer(m: &Monitor) -> Option<(u16, u16)> {
    let c = hypr::ask("cursorpos").await.ok()?;
    let of = |v: i64, from: i32, n: i32| {
        let v = v - from as i64;
        (0..n as i64).contains(&v).then(|| ((v as f32 + 0.5) / n as f32 * 65535.0) as u16)
    };
    Some((of(c["x"].as_i64()?, m.at.0, m.logical.0)?, of(c["y"].as_i64()?, m.at.1, m.logical.1)?))
}

/// The window in front, as a part of the monitor that is looked at (all of 1 in each direction).
pub async fn window(watching: Option<&str>) -> Value {
    let found = async {
        let (w, all) = (hypr::ask("activewindow").await?, hypr::ask("monitors").await?);
        let m = all.as_array().into_iter().flatten().find(|m| m["name"].as_str() == watching).context("no such monitor")?.clone();
        if w["address"].as_str().is_none_or(str::is_empty) || w["monitor"] != m["id"] {
            bail!("nothing is in front there");
        }
        let f = |v: &Value| v.as_f64().unwrap_or(0.0);
        let scale = f(&m["scale"]).max(0.1);
        let turned = f(&m["transform"]) as i64 % 2 == 1;
        let (a, b) = (f(&m["width"]) / scale, f(&m["height"]) / scale);
        let (mw, mh) = if turned { (b, a) } else { (a, b) };
        Ok::<_, anyhow::Error>(json!({ "k": "window", "id": w["address"], "x": (f(&w["at"][0]) - f(&m["x"])) / mw, "y": (f(&w["at"][1]) - f(&m["y"])) / mh,
            "w": f(&w["size"][0]) / mw, "h": f(&w["size"][1]) / mh }))
    };
    found.await.unwrap_or_else(|_| json!({ "k": "window" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_in_their_order() {
        let w = |id: i64, name: &str, monitor: &str| json!({ "id": id, "name": name, "monitor": monitor });
        let all = json!([w(7, "7", "A"), w(-1337, "music", "A"), w(2, "2", "A"), w(3, "3", "B"), w(-98, "special:scratchpad", "A")]);
        let (names, at) = spaces(&all, Some("A"), 7);
        assert_eq!((names.iter().map(|n| &*n.1).collect::<Vec<_>>(), at), (vec!["2", "7", "music"], 1));
        assert_eq!(spaces(&all, Some("B"), 3), (vec![(3, "3".into())], 0));
        assert_eq!(spaces(&json!([]), Some("B"), 4), (vec![(4, "4".into())], 0));
    }

    #[test]
    fn shortcuts_by_name() {
        let b = |key: &str, code: u32, mask: u32, name: &str| json!({ "key": key, "keycode": code, "modmask": mask, "description": name, "submap": "" });
        let mut wheel = b("mouse_down", 0, 64, "Next workspace");
        wheel["mouse"] = false.into();
        let mut late = b("Q", 0, 64, "On release");
        late["release"] = true.into();
        let all = json!([b("RETURN", 0, 64, "Terminal"), b("", 10, 65, "Move window to workspace 1"), b("comma", 0, 65, "Clear"), wheel, late,
            b("XF86Launch9", 0, 0, "Nothing we could press"), b("B", 0, 65, "Browser"), b("RETURN", 0, 65, "Browser"), b("K", 0, 64, "")]);
        let found = named(&all);
        let found: Vec<(&str, &[u16])> = found.iter().map(|(n, k)| (&**n, &**k)).collect();
        assert_eq!(found, [("Terminal", &[125, 28][..]), ("Move window to workspace 1", &[125, 42, 2]), ("Clear", &[125, 42, 51]), ("Browser", &[125, 42, 48]),
            ("Browser", &[125, 42, 28])]);
    }
}
