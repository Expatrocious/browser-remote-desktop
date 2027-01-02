//! What a page asks for in words, and the answer.

use super::talk::{Talk, codec};
use super::{House, desktop};
use crate::screen::desk::Ask;
use crate::screen::plan::Area;
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

/// Does it beside everything else. An answer goes back if the page gave its wish a number.
pub fn carry_out(house: Arc<House>, talk: Arc<Talk>, v: Value) {
    // what the thread of the screen does needs no waiting, and must stay in order
    match v["do"].as_str().unwrap_or("") {
        "again" => return house.desk.ask(Ask::Again(talk.id)),
        "speaks" => return house.desk.ask(Ask::Speaks(talk.id, codec(&v["codecs"]))),
        "view" => return house.desk.ask(Ask::View(talk.id, area(&v))),
        "sleep" => return house.desk.ask(Ask::Sleep(talk.id, v["on"] == true)),
        "saver" => return house.desk.ask(Ask::Saver(talk.id, v["on"] == true)),
        "note" => {
            let clean: String = v["say"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii() && !c.is_control()).take(300).collect();
            return eprintln!("page {}: {clean}", talk.id);
        }
        _ => {}
    }
    tokio::spawn(async move {
        let mut a = match wish(&house, &talk, &v).await {
            Ok(a) => a,
            Err(e) => json!({ "k": "answer", "no": format!("{e:#}") }),
        };
        if !v["id"].is_null() {
            a["re"] = v["id"].clone();
            talk.words(&a);
        }
    });
}

/// A part of the picture in pixels.
fn area(v: &Value) -> Option<Area> {
    let n = |k: &str| v[k].as_f64().filter(|n| n.is_finite()).map(|n| n.clamp(0.0, 65535.0) as u32);
    let (l, t, r, b) = (n("l")?, n("t")?, n("r")?, n("b")?);
    (l < r && t < b).then_some(Area { l, t, r, b })
}

/// Up to four keys, one after the other, as the browser names them: 125, 47 is Super+V.
pub fn keys(v: impl Iterator<Item = u64>) -> Vec<u16> {
    v.filter(|k| (1..700).contains(k)).map(|k| k as u16).take(4).collect()
}

async fn wish(house: &Arc<House>, talk: &Arc<Talk>, v: &Value) -> Result<Value> {
    Ok(match v["do"].as_str().unwrap_or("") {
        "watch" => {
            let (s, name) = (house.desk.state(), v["name"].as_str().unwrap_or(""));
            let name = if desktop::privacy_on() && !name.starts_with(desktop::COPY) { format!("{}{name}", desktop::COPY) } else { name.to_owned() };
            if !s.monitors.iter().any(|m| m.name == name) {
                bail!("there is no such monitor");
            }
            house.desk.ask(Ask::Watch(name));
            json!({ "k": "answer" })
        }
        "monitors" => desktop::monitors(&house.desk.state()).await,
        "privacy" => {
            let done = match v["action"].as_str() {
                Some(a) => desktop::set_privacy(a).await,
                None => Ok(()),
            };
            // the monitors change with it, and everybody should know
            let now = desktop::privacy();
            house.hub.tell(&now);
            house.hub.tell(&desktop::monitors(&house.desk.state()).await);
            done?;
            now
        }
        "overview" => {
            if let Some(a) = v["action"].as_str() {
                let _one = house.overview.lock().await;
                desktop::set_overview(a == "open").await?;
            }
            let now = desktop::overview().await;
            house.hub.tell(&now);
            if now["open"] == true {
                house.watch_overview();
            }
            now
        }
        "window" => {
            // (after a click the window manager needs a moment until the right one is in front)
            tokio::time::sleep(Duration::from_millis(v["after"].as_u64().unwrap_or(0).min(2000))).await;
            desktop::window(house.desk.state().watching.as_deref()).await
        }
        "space" => desktop::space(v["by"].as_i64().unwrap_or(1).signum(), house.desk.state().watching.as_deref()).await?,
        "sound" => {
            talk.hears.store(if v["on"] == true { 1 + (v["plain"] == true) as u8 } else { 0 }, Relaxed);
            house.listen();
            json!({ "k": "answer" })
        }
        // puts a text on the desktop's clipboard, and presses the keys that paste it
        "clip" => {
            house.clip.as_ref().context("the clipboard is out of reach")?.put_text(v["text"].as_str().unwrap_or("")).await?;
            house.hands.chord(&keys(v["keys"].as_array().into_iter().flatten().filter_map(Value::as_u64)));
            json!({ "k": "answer" })
        }
        "shortcuts" => desktop::shortcuts().await,
        "typeable" => json!({ "k": "answer", "not": house.hands.untypeable(v["text"].as_str().unwrap_or("")) }),
        other => bail!("unknown wish: {}", other.chars().take(20).collect::<String>()),
    })
}
