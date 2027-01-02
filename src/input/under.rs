//! The same scrolling means very different ways to different programs: of one unit Chromium makes twelve, a Qt program
//! one. For things to stay under the finger that moves them, each program is told what makes it go just as far. Which
//! program that is, is looked up when a gesture begins: the window under the pointer, and what it is built with.

use crate::hypr;
use crate::screen::eyes::Monitor;
use crate::session::now;
use serde_json::Value;
use std::collections::HashMap;

/// How a program is scrolled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Way {
    /// like fingers on a touchpad, with a beginning and an end. Otherwise "continuous", like a ball that is rolled: most
    /// programs take both alike, and the window manager slows only the first down, for some windows more than for others.
    pub finger: bool,
    /// how far it goes for each unit it is told, in units of the desktop
    pub per: f64,
    /// So many small steps come first in every gesture, because it loses the first ones, whatever they say.
    pub first: u8,
    /// Of every step it takes only whole multiples of this, and forgets the rest. 0: it takes everything.
    grain: f64,
}

const fn way(per: f64) -> Way {
    Way { finger: false, per, first: 0, grain: 0.0 }
}

const fn finger(per: f64) -> Way {
    Way { finger: true, per, first: 0, grain: 0.0 }
}

/// The Chromium family: also Electron, Steam.
const CHROMIUM: Way = way(12.0);
/// Where nobody knows better: in between, so that it is never hopeless.
const USUAL: Way = way(4.0);
/// So long after the last scrolling it is a new gesture, and something else may lie there.
const PAUSE: f64 = 300.0;
/// While the pointer moves and something is scrolled at the same time, not more looks than one in so many milliseconds.
const BETWEEN: f64 = 150.0;

/// What the files a program has open say about what it is made of. All measured (tests/new/follow.mjs), except Alacritty,
/// Telegram and what Qt makes without Quick, whose own sources say so.
fn built_with(maps: &str, height: f64) -> Way {
    let has = |name: &str| maps.contains(name);
    if has("/libxul.so") {
        finger(4.0)                             // the Firefox family; "continuous" would go by lines there
    } else if has("/libQt6WebEngineCore.so") || has("/Telegram\n") {
        finger(1.0)
    } else if has("/libQt6Quick.so") || has("/libQt5Quick.so") {
        // Also the panels of a desktop made with Quickshell. "Continuous" would be a mouse's wheel there, which gains speed.
        // It loses three steps, and one more if it had no time and took two for one.
        Way { first: 4, ..finger(1.0) }
    } else if has("/icudtl.dat") {
        CHROMIUM
    } else if has("/ghostty\n") {
        way(9.5)
    } else if has("/foot\n") {
        way(4.2)
    } else if has("/alacritty\n") {
        way(3.0)
    } else if has("/libvcllo.so") || has("/libmergedlo.so") {
        way(5.0)                                // LibreOffice
    } else if has("/libgtk-4.so") {
        way(2.5)
    } else if has("/libQt6Widgets.so") || has("/libQt5Widgets.so") {
        way(6.0)
    } else if has("/libgtk-3.so") {
        way(height.max(100.0).powf(2.0 / 3.0) / 10.0)
    } else {
        USUAL
    }
}

/// Programs that do not show us their files (locked away by another sandbox than ours): known by their names.
fn called(names: &str) -> Way {
    let names = names.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|n| names.contains(n));
    if has(&["firefox", "librewolf", "zen-browser", "waterfox", "floorp"]) {
        finger(4.0)
    } else if has(&["chrom", "brave", "vivaldi", "msedge", "opera", "electron", "steam", "obsidian", "discord", "spotify", "signal", "slack", "code"]) {
        CHROMIUM
    } else if has(&["ghostty"]) {
        way(9.5)
    } else {
        USUAL
    }
}

struct Spot<'a> {
    /// by which the window manager knows a window; panels have none
    window: Option<&'a str>,
    class: &'a str,
    pid: u64,
    height: f64,
    x11: bool,
}

/// What lies at this place of the desktop. `panels`: names of those that opened while we were here. (Others are always
/// there and cover more than one sees, like the strip around a dock.)
fn topmost<'a>(windows: &'a Value, layers: &'a Value, panels: &[String], at: (f64, f64)) -> Option<Spot<'a>> {
    let n = |v: &Value| v.as_f64().unwrap_or(0.0);
    let inside = |x: f64, y: f64, w: f64, h: f64| (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1);
    let panel = layers.as_object().into_iter().flat_map(|o| o.values()).flat_map(|m| ["3", "2"].map(|l| &m["levels"][l]))
        .flat_map(|l| l.as_array().into_iter().flatten())
        .find(|l| panels.iter().any(|p| l["namespace"] == **p) && inside(n(&l["x"]), n(&l["y"]), n(&l["w"]), n(&l["h"])));
    if let Some(p) = panel {
        return Some(Spot { window: None, class: "", pid: p["pid"].as_u64()?, height: n(&p["h"]), x11: false });
    }
    let w = windows.as_array()?.iter().enumerate()
        .filter(|(_, w)| w["mapped"] != false && w["hidden"] != true && w["visible"] != false && w["acceptsInput"] != false)
        .filter(|(_, w)| inside(n(&w["at"][0]), n(&w["at"][1]), n(&w["size"][0]), n(&w["size"][1])))
        .max_by_key(|(i, w)| {
            let special = w["workspace"]["type"] == "special" || w["workspace"]["name"].as_str().is_some_and(|s| s.starts_with("special"));
            let (full, over) = (n(&w["fullscreen"]) > 0.0, w["floating"] == true);
            (w["pinned"] == true, special, full || over && w["allowedOverFullscreen"] == true, over, *i)
        })?.1;
    Some(Spot { window: w["address"].as_str(), class: w["class"].as_str().unwrap_or(""), pid: w["pid"].as_u64()?, height: n(&w["size"][1]), x11: w["xwayland"] == true })
}

#[derive(Default)]
pub struct Under {
    /// the one that is looked at
    pub monitor: Option<Monitor>,
    panels: Vec<String>,
    known: HashMap<(String, u64), Way>,
    now: Option<Way>,
    at: Option<(u16, u16)>,
    looked: f64,
    last: f64,
    /// what was too little to be told
    rest: (f64, f64),
}

impl Under {
    /// A panel of the desktop (a menu, the search, …) opened or closed.
    pub fn panel(&mut self, name: &str, open: bool) {
        if open {
            self.panels.push(name.to_owned());
        } else if let Some(i) = self.panels.iter().position(|p| p == name) {
            self.panels.remove(i);
        }
        self.over();
    }

    /// The desktop began anew.
    pub fn forget(&mut self) {
        (self.panels, self.known) = (Vec::new(), HashMap::new());
        self.over();
    }

    /// Is scrolling there a new gesture, before which one has to look what lies there?
    pub fn is_new(&self, place: Option<(u16, u16)>) -> bool {
        let t = now();
        t - self.last > PAUSE || place != self.at && t - self.looked > BETWEEN
    }

    pub fn begin(&mut self, place: Option<(u16, u16)>) {
        (self.now, self.at, self.looked, self.rest) = (self.look(place), place, now(), (0.0, 0.0));
    }

    /// How what lies there is scrolled.
    pub fn way(&mut self) -> Way {
        self.last = now();
        self.now.unwrap_or(USUAL)
    }

    /// What to tell the program there so that it goes this far.
    pub fn share(&mut self, x: f64, y: f64) -> (f64, f64) {
        let way = self.now.unwrap_or(USUAL);
        (tell(x / way.per, way.grain, &mut self.rest.0), tell(y / way.per, way.grain, &mut self.rest.1))
    }

    /// The fingers have left: what comes next is a new gesture, and something else may lie there.
    pub fn over(&mut self) {
        self.last = f64::NEG_INFINITY;
    }

    fn look(&mut self, place: Option<(u16, u16)>) -> Option<Way> {
        let all = hypr::ask_now("[[BATCH]]j/clients;j/layers;j/cursorpos;j/getoption xwayland:force_zero_scaling;j/getoption input:touchpad:scroll_factor").ok()?;
        let mut all = serde_json::Deserializer::from_str(&all).into_iter::<Value>();
        let mut next = || all.next().and_then(Result::ok).unwrap_or_default();
        let (windows, layers, pointer, zero, slowed) = (next(), next(), next(), next(), next());
        let m = self.monitor.as_ref();
        let on = |p: u16, from: i32, n: i32| from as f64 + p as f64 * n as f64 / 65536.0;
        let at = match (place, m) {
            (Some(p), Some(m)) => (on(p.0, m.at.0, m.logical.0), on(p.1, m.at.1, m.logical.1)),
            _ => (pointer["x"].as_f64()?, pointer["y"].as_f64()?),
        };
        let s = topmost(&windows, &layers, &self.panels, at)?;
        let of = |s: &Spot, what: &str| std::fs::read(format!("/proc/{}/{what}", s.pid)).map(|m| String::from_utf8_lossy(&m).into_owned());
        let built = |s: &Spot| match of(s, "maps") {
            Ok(m) if !m.is_empty() => built_with(&m, s.height),
            _ => called(&format!("{} {}", s.class, of(s, "cmdline").unwrap_or_default().split('\0').next().unwrap_or_default())),
        };
        let but = |way: Way, factor: Option<f64>| {
            let f = factor.filter(|f| *f > 0.01).unwrap_or(1.0);
            Way { per: way.per * f, grain: way.grain / f, ..way }
        };
        let Some(window) = s.window else {
            let way = built(&s);
            return Some(but(way, slowed["float"].as_f64().filter(|_| way.finger)));
        };
        if self.known.len() > 200 {
            self.known.clear();
        }
        let mut way = *self.known.entry((window.to_owned(), s.pid)).or_insert_with(|| built(&s));
        if s.x11 {
            // it only learns from the first one where its wheel stands
            way.first = way.first.max(1);
            if way == (Way { first: 1, ..CHROMIUM }) {
                way.grain = 1.0 / way.per;
            }
        }
        if s.x11 && (zero["bool"] == true || zero["int"] == 1) {
            // programs for X11 know nothing of a monitor whose things are enlarged, and count its pixels
            way.per /= m.map_or(1.0, |m| m.size.0 as f64 / (m.logical.0 as f64).max(1.0)).max(1.0);
        }
        let prop = if way.finger { "scroll_touchpad" } else { "scroll_mouse" };
        let f = hypr::ask_now(&format!("j/getprop address:{window} {prop}")).ok().and_then(|a| serde_json::from_str::<Value>(&a).ok()?[prop].as_f64());
        Some(but(way, f))
    }
}

/// Amounts travel in steps of 1/256. What is lost by that, or by a program that takes only whole multiples of something,
/// goes along with the next one.
fn tell(v: f64, grain: f64, rest: &mut f64) -> f64 {
    let want = v + *rest;
    if grain > 0.0 {
        let whole = (want / grain).round() * grain;
        *rest = want - whole;
        // (a little more, so that it never lies just below)
        return if whole == 0.0 { 0.0 } else { ((whole.abs() * 256.0).floor() + 1.0).copysign(whole) / 256.0 };
    }
    let told = (want * 256.0).round() / 256.0;
    *rest = want - told;
    told
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn window(at: [i32; 2], size: [i32; 2], pid: u64, more: Value) -> Value {
        let mut w = json!({ "address": format!("0x{pid}"), "mapped": true, "hidden": false, "visible": true, "acceptsInput": true, "at": at, "size": size, "pid": pid, "floating": true, "fullscreen": 0 });
        more.as_object().unwrap().iter().for_each(|(k, v)| w[k] = v.clone());
        w
    }

    #[test]
    fn the_window_on_top_is_the_one() {
        let w = json!([
            window([0, 0], [800, 600], 1, json!({})),
            window([100, 100], [800, 600], 2, json!({})),
            window([200, 200], [800, 600], 3, json!({ "visible": false })),
            window([0, 0], [2400, 1350], 4, json!({ "floating": false, "xwayland": true })),
        ]);
        let l = json!({ "A": { "levels": {
            "2": [{ "x": 0, "y": 0, "w": 2400, "h": 200, "namespace": "dock", "pid": 8 }],
            "3": [{ "x": 300, "y": 300, "w": 100, "h": 100, "namespace": "menu", "pid": 9 }] } } });
        let pid = |panels: &[&str], x: f64, y: f64| topmost(&w, &l, &panels.iter().map(|p| p.to_string()).collect::<Vec<_>>(), (x, y)).map(|s| (s.pid, s.x11));
        assert_eq!(pid(&[], 50.0, 50.0), Some((1, false)));
        assert_eq!(pid(&[], 350.0, 350.0), Some((2, false)));
        assert_eq!(pid(&["menu"], 350.0, 350.0), Some((9, false)));
        assert_eq!(pid(&["menu"], 450.0, 350.0), Some((2, false)));
        assert_eq!(pid(&["menu"], 2000.0, 1000.0), Some((4, true)));
        assert_eq!(pid(&[], 2500.0, 1000.0), None);
    }

    #[test]
    fn what_fills_the_screen_hides_the_others() {
        let w = json!([
            window([0, 0], [800, 600], 1, json!({ "allowedOverFullscreen": false })),
            window([0, 0], [2400, 1350], 2, json!({ "floating": false, "fullscreen": 2 })),
            window([500, 0], [300, 600], 3, json!({ "allowedOverFullscreen": true })),
        ]);
        let pid = |x: f64| topmost(&w, &Value::Null, &[], (x, 50.0)).map(|s| s.pid);
        assert_eq!((pid(50.0), pid(600.0)), (Some(2), Some(3)));
    }

    #[test]
    fn programs_are_known_by_their_files() {
        let of = |m: &str| built_with(m, 1000.0);
        assert_eq!(of("7f0 r--p /usr/lib/libgtk-3.so.0\n7f1 r--p /usr/lib/firefox/libxul.so\n"), finger(4.0));
        assert_eq!(of("7f0 r--p /usr/lib/libQt6Quick.so.6\n7f1 r--p /usr/lib/libQt6Widgets.so.6\n"), Way { first: 4, ..finger(1.0) });
        assert_eq!(of("7f0 r--p /opt/x/icudtl.dat\n7f1 r--p /usr/lib/libgtk-3.so.0\n"), way(12.0));
        assert_eq!(of("7f0 r--p /usr/bin/ghostty\n7f1 r--p /usr/lib/libgtk-4.so.1\n"), way(9.5));
        assert_eq!(of("7f1 r--p /usr/lib/libgtk-4.so.1\n"), way(2.5));
        assert_eq!(of("7f1 r--p /usr/lib/libgtk-3.so.0\n").per.round(), 10.0);
        assert_eq!(of("nothing"), USUAL);
        assert_eq!((called("org.chromium.Chromium /usr/lib/chromium/chromium"), called("LibreWolf "), called("x")), (way(12.0), finger(4.0), USUAL));
    }

    #[test]
    fn nothing_is_lost_on_the_way() {
        let mut rest = 0.0;
        let told: f64 = (0..1000).map(|_| tell(1.0 / 12.0, 0.0, &mut rest)).sum();
        assert!((told * 12.0 - 1000.0).abs() < 0.05, "{told}");
        // one that makes twelve of it, and cuts off what is no whole number
        for step in [25.71, -3.4, 0.3] {
            let mut rest = 0.0;
            let gone: f64 = (0..1000).map(|_| (tell(step / 12.0, 1.0 / 12.0, &mut rest) * 12.0).trunc()).sum();
            assert!((gone - 1000.0 * step).abs() <= 0.51, "{gone} {step}");
        }
    }
}
