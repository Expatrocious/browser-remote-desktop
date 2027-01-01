//! What a page asks for in words, and the answer.

use super::talk::{Talk, codec};
use super::{House, desktop};
use crate::screen::desk::Ask;
use crate::screen::plan::Area;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Does it beside everything else. An answer goes back if the page gave its wish a number.
pub fn carry_out(house: Arc<House>, talk: Arc<Talk>, v: Value) {
    // what the thread of the screen does needs no waiting, and must stay in order
    match v["do"].as_str().unwrap_or("") {
        "again" => return house.desk.ask(Ask::Again(talk.id)),
        "speaks" => return house.desk.ask(Ask::Speaks(talk.id, codec(&v["codecs"]))),
        "view" => return house.desk.ask(Ask::View(talk.id, area(&v))),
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

async fn wish(house: &Arc<House>, talk: &Arc<Talk>, v: &Value) -> Result<Value> {
    let _ = talk;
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
            now
        }
        "window" => {
            // (after a click the window manager needs a moment until the right one is in front)
            tokio::time::sleep(Duration::from_millis(v["after"].as_u64().unwrap_or(0).min(2000))).await;
            desktop::window(house.desk.state().watching.as_deref()).await
        }
        "typeable" => json!({ "k": "answer", "not": house.hands.untypeable(v["text"].as_str().unwrap_or("")) }),
        other => bail!("unknown wish: {}", other.chars().take(20).collect::<String>()),
    })
}
