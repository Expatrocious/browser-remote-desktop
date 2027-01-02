//! What can be done from a terminal on this computer: see who is connected, move the pointer, type, let others in.

use crate::serve::control::ask;
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::process::{Command, Stdio};

fn number(s: &str) -> Result<f64> {
    s.parse().with_context(|| format!("{s} is no number"))
}

fn hands(steps: Vec<Value>) -> Result<()> {
    ask("hands", json!({ "steps": steps })).map(|_| ())
}

/// Places are in units of the desktop, as `hyprctl` tells them.
pub fn pointer(what: &str, args: &[&str]) -> Result<()> {
    let at = |i: usize| -> Result<Value> { Ok(json!({ "to": [number(args.get(i).context("where?")?)?, number(args.get(i + 1).context("where?")?)?] })) };
    let click = |b: u8| [json!({ "press": b }), json!({ "wait": 40 }), json!({ "release": b }), json!({ "wait": 60 })];
    // (a moment for what lies under the pointer to notice it)
    let mut steps = vec![at(0)?, json!({ "wait": 120 })];
    match what {
        "move" => {}
        "click" => steps.extend(click(0)),
        "rclick" => steps.extend(click(2)),
        "dclick" => steps.extend(click(0).into_iter().chain(click(0))),
        "scroll" => {
            let n = number(args.get(2).context("how many notches?")?)?;
            for _ in 0..(n.abs() as u32).min(200) {
                steps.extend([json!({ "wheel": [0, n.signum()] }), json!({ "wait": 30 })]);
            }
        }
        "drag" => {
            let (a, b) = (at(0)?, at(2)?);
            steps.extend([json!({ "press": 0 }), json!({ "wait": 80 })]);
            for i in 1..=12 {
                let between = |k: usize| a["to"][k].as_f64().unwrap_or(0.0) + (b["to"][k].as_f64().unwrap_or(0.0) - a["to"][k].as_f64().unwrap_or(0.0)) * i as f64 / 12.0;
                steps.extend([json!({ "to": [between(0), between(1)] }), json!({ "wait": 16 })]);
            }
            steps.extend([json!({ "wait": 60 }), json!({ "release": 0 })]);
        }
        _ => bail!("unknown command {what}"),
    }
    hands(steps)
}

pub fn keys(names: &[&str]) -> Result<()> {
    hands(names.iter().flat_map(|k| [json!({ "key": k }), json!({ "wait": 60 })]).collect())
}

pub fn text(words: &str) -> Result<()> {
    // (in pieces: some programs lose characters that all come at once)
    let all: Vec<char> = words.chars().collect();
    hands(all.chunks(8).flat_map(|c| [json!({ "text": c.iter().collect::<String>() }), json!({ "wait": 16 })]).collect())
}

pub fn status() -> Result<()> {
    let (s, _) = crate::check::answers()?;
    println!("Remote Desktop {} shows {}", s["version"].as_str().unwrap_or("?"), s["watching"].as_str().unwrap_or("no monitor yet"));
    let pages = s["pages"].as_array().cloned().unwrap_or_default();
    if pages.is_empty() {
        println!("nobody is connected");
    }
    for p in pages {
        let what = match p["codec"].as_str().unwrap_or("") {
            "" => "nothing yet",
            "jpeg" => "plain pictures",
            c if c.starts_with("avc") => "H.264 video",
            _ => "HEVC video",
        };
        println!("  page {}: {}, {what}, {:.0} ms away, {:.0} Mbit/s{}", p["id"], p["way"].as_str().unwrap_or("?"), p["trip"].as_f64().unwrap_or(0.0),
            p["rate"].as_f64().unwrap_or(0.0), if p["sound"] == true { ", with sound" } else { "" });
    }
    Ok(())
}

fn tailscale(args: &[&str]) -> Result<bool> {
    Ok(Command::new("tailscale").args(args).stdin(Stdio::null()).status().context("tailscale is not installed")?.success())
}

fn quietly(args: &[&str]) {
    let _ = Command::new("tailscale").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

pub const PUBLISH: &str = "Who can reach this desktop's page?

  remote-desktop publish private   only devices signed in to your Tailscale
  remote-desktop publish public    anyone with the link (the password page is then on the internet)
  remote-desktop publish off       nobody but this computer
  remote-desktop publish status    show the address";

/// The service knows its own; otherwise the usual one.
fn port() -> String {
    crate::check::answers().map_or(crate::serve::Places::usual().port, |s| s.1).to_string()
}

pub fn publish(who: &str) -> Result<()> {
    if !Command::new("tailscale").arg("status").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().context("tailscale is not installed")?.success() {
        bail!("Tailscale is not signed in yet. Run: tailscale up");
    }
    match who {
        "private" => {
            quietly(&["funnel", "--https=443", "off"]);
            tailscale(&["serve", "--bg", &port()])?;
        }
        "public" => {
            quietly(&["serve", "--https=443", "off"]);
            tailscale(&["funnel", "--bg", &port()])?;
        }
        "off" => {
            quietly(&["funnel", "--https=443", "off"]);
            quietly(&["serve", "--https=443", "off"]);
            println!("The remote desktop is no longer published.");
        }
        "status" => {}
        _ => bail!("{PUBLISH}"),
    }
    tailscale(&["serve", "status"])?;
    Ok(())
}
