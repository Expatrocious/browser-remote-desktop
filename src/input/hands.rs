//! The hands: a pointer and a keyboard of our own on the desktop, moved by what the pages say. Works straight from the
//! thread that hears them; nothing waits in between.

use super::keymap::{Keymap, State, Stroke};
use super::packet::{Act, Guest, Packet};
use super::under::Under;
use crate::screen::eyes::Monitor;
use crate::session::{self, now};
use crate::util::{lock, task};
use anyhow::{Context as _, Result};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::os::fd::{AsFd as _, FromRawFd as _};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_output, wl_output::WlOutput, wl_pointer::{Axis, AxisSource, ButtonState}, wl_registry, wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1};
use wayland_protocols_wlr::virtual_pointer::v1::client::{zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1};

/// Places come in so many parts of the monitor, rounded up: then a whole unit of the desktop stays that one.
const WHOLE: u32 = 65536;
/// Modifiers as the keymap counts them.
const SHORTCUT: u32 = 4 | 8 | 64;
/// So long a page may say nothing while a key is down. Then the key is let go, or programs would repeat it on and on.
/// (They begin with that after 250 ms here.)
const SILENCE: f64 = 180.0;
/// How quickly things that were pushed slow down, each millisecond: as on an iPhone.
const SLOWER: f64 = 0.998;
/// After so long without a movement the fingers have left.
const LEFT: f64 = 250.0;
/// Between the small steps that come first: a program that hears two at once takes them for one. (The clock that wakes us
/// counts whole milliseconds: this makes one of it, a whole one would make two.)
const APART: f64 = 0.3;
/// Steps of what rolls on: two for every picture of a usual monitor.
const STEP: f64 = 1000.0 / 120.0;

#[derive(Default)]
struct Outputs {
    all: Vec<(u32, WlOutput, String)>,
    /// monitors came or went: a pointer bound to one of them may hang in the air
    changed: bool,
}

/// Everything that belongs to one connection to the window manager.
struct Body {
    conn: Connection,
    queue: EventQueue<Outputs>,
    outputs: Outputs,
    seat: WlSeat,
    pointers: ZwlrVirtualPointerManagerV1,
    /// with the monitor it is bound to
    pointer: Option<(Option<String>, ZwlrVirtualPointerV1)>,
    keyboard: ZwpVirtualKeyboardV1,
    state: State,
    strokes: HashMap<char, Stroke>,
    told: (u32, u32, u32, u32),
}

/// Scrolling in one go, until the fingers have left. (Some programs want to be told when that is.)
#[derive(Default)]
struct Gesture {
    /// down, across
    axes: [bool; 2],
    last: f64,
    /// so many small steps still come first, each at a moment of its own, and this waits for them
    small: u8,
    kept: (f64, f64),
}

struct Roll {
    guest: u64,
    speed: (f64, f64),
    at: f64,
}

#[derive(Default)]
struct Inner {
    body: Option<Body>,
    /// not before this moment another try
    again: f64,
    why: String,
    aim: Option<String>,
    guests: HashMap<u64, Guest>,
    roll: Option<Roll>,
    gesture: Option<Gesture>,
    /// what is being scrolled
    under: Under,
    /// where we put the pointer, if it is still there
    place: Option<(u16, u16)>,
    moved: f64,
}

pub struct Hands {
    inner: Mutex<Inner>,
    /// something goes on by itself: rolls, or has to be watched
    awake: tokio::sync::Notify,
}

fn ms(t: f64) -> u32 {
    // the clock every other device's events carry
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    let real = ts.tv_sec as f64 * 1e3 + ts.tv_nsec as f64 / 1e6;
    (real - (now() - t)) as u64 as u32
}

impl Body {
    fn open() -> Result<Body> {
        let conn = session::wayland()?;
        let (globals, mut queue) = registry_queue_init::<Outputs>(&conn)?;
        let qh = queue.handle();
        let what = "this window manager does not let us use pointer and keyboard";
        let seat: WlSeat = globals.bind(&qh, 1..=7, ()).context(what)?;
        let pointers: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ()).context(what)?;
        let keyboards: ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ()).context(what)?;
        let mut outputs = Outputs::default();
        for g in globals.contents().clone_list() {
            if g.interface == WlOutput::interface().name {
                outputs.add(globals.registry(), g.name, g.version, &qh);
            }
        }
        let (map, strokes) = Keymap::ours()?;
        let keyboard = keyboards.create_virtual_keyboard(&seat, &qh, ());
        let text = map.text();
        let mut file = unsafe {
            let fd = libc::memfd_create(c"keymap".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            std::fs::File::from_raw_fd(fd)
        };
        file.write_all(text.as_bytes())?;
        file.write_all(&[0])?;
        keyboard.keymap(1, file.as_fd(), text.len() as u32 + 1);
        queue.roundtrip(&mut outputs)?;
        Ok(Body { conn, queue, outputs, seat, pointers, pointer: None, keyboard, state: State::new(&map), strokes, told: (0, 0, 0, 0) })
    }

    /// Takes in what the window manager has to say (never waits).
    fn listen(&mut self) -> Result<()> {
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.outputs)?;
        if std::mem::take(&mut self.outputs.changed) && let Some((_, p)) = self.pointer.take() {
            p.destroy();
        }
        Ok(())
    }

    /// The pointer on the monitor that is looked at. None: that one is not there. (Without a monitor of its own the pointer
    /// would go over all of them at once, and never be where it should.)
    fn pointer(&mut self, aim: &Option<String>) -> Option<ZwlrVirtualPointerV1> {
        if self.pointer.as_ref().is_none_or(|p| p.0 != *aim) {
            if let Some((_, old)) = self.pointer.take() {
                old.destroy();
            }
            let bound = self.pointers.version() >= 2;
            // (one that came a moment ago has not told its name yet)
            for _ in 0..2 {
                if !bound || self.outputs.named(aim).is_some() {
                    break;
                }
                self.queue.roundtrip(&mut self.outputs).ok()?;
            }
            self.outputs.changed = false;
            let qh = self.queue.handle();
            let p = if bound {
                let output = self.outputs.named(aim)?;
                self.pointers.create_virtual_pointer_with_output(Some(&self.seat), Some(output), &qh, ())
            } else {
                self.pointers.create_virtual_pointer(Some(&self.seat), &qh, ())
            };
            self.pointer = Some((aim.clone(), p));
        }
        self.pointer.as_ref().map(|p| p.1.clone())
    }

    fn tell(&mut self, mods: (u32, u32, u32, u32)) {
        if mods != self.told {
            self.told = mods;
            self.keyboard.modifiers(mods.0, mods.1, mods.2, mods.3);
        }
    }

    fn key(&mut self, t: f64, key: u32, down: bool) {
        self.state.key(key, down);
        self.keyboard.key(ms(t), key, down as u32);
        self.tell(self.state.mods());
    }

    /// Types characters. Those that lie nowhere are left out; the page knows them and offers to paste.
    fn text(&mut self, t: f64, text: &str) {
        let real = self.state.mods();
        for c in text.chars() {
            let key = match c {
                '\n' | '\r' => Some(Stroke { key: 28, mods: 0, group: 0 }),
                '\t' => Some(Stroke { key: 15, mods: 0, group: 0 }),
                _ => self.strokes.get(&c).copied(),
            };
            let Some(s) = key else { continue };
            // with Ctrl, Alt or Super held it is a shortcut: they count; otherwise only what the character needs
            self.tell((s.mods | real.0 & SHORTCUT, 0, 0, s.group));
            self.keyboard.key(ms(t), s.key, 1);
            self.keyboard.key(ms(t), s.key, 0);
        }
        self.tell(real);
    }
}

impl Hands {
    pub fn start() -> Arc<Hands> {
        let hands = Arc::new(Hands { inner: Default::default(), awake: Default::default() });
        let h = hands.clone();
        task("input", async move {
            loop {
                let wait = h.beat().unwrap_or(Duration::from_secs(3600));
                let _ = tokio::time::timeout(wait, h.awake.notified()).await;
            }
        });
        hands
    }

    /// The monitor that is looked at from now on.
    pub fn aim(&self, monitor: Option<Monitor>) {
        let mut i = lock(&self.inner);
        i.aim = monitor.as_ref().map(|m| m.name.clone());
        i.under.monitor = monitor;
    }

    /// A panel of the desktop opened or closed. None: the desktop itself is gone.
    pub fn panel(&self, which: Option<(&str, bool)>) {
        let under = &mut lock(&self.inner).under;
        match which {
            Some((name, open)) => under.panel(name, open),
            None => under.forget(),
        }
    }

    /// The pointer is there now. If that is somewhere else than where we put it, somebody else or a program moved it.
    pub fn seen(&self, at: Option<(u16, u16)>) {
        let mut i = lock(&self.inner);
        let near = |a: (u16, u16), b: (u16, u16)| a.0.abs_diff(b.0) < 50 && a.1.abs_diff(b.1) < 50;
        if now() - i.moved > 150.0 && !at.is_some_and(|at| i.place.is_some_and(|p| near(p, at))) {
            i.place = None;
        }
    }

    /// For programs on this computer: does this right away.
    pub fn now(&self, to: Option<(u16, u16)>, act: Option<Act>) -> Result<()> {
        let mut i = lock(&self.inner);
        let t = now();
        i.body().context("the desktop is out of reach")?;
        // (the pages are counted from 1)
        i.guests.entry(0).or_default().heard = t;
        if let Some(p) = to {
            i.go(t, p);
        }
        if let Some(a) = act {
            i.act(0, t, a);
        }
        i.body.as_ref().context("the desktop is out of reach")?.conn.flush()?;
        Ok(())
    }

    /// Where we put the pointer last.
    pub fn place(&self) -> (u16, u16) {
        lock(&self.inner).place.unwrap_or((32768, 32768))
    }

    /// Presses these keys one after the other, and lets them go: a shortcut. What somebody holds down already counts as
    /// well, and stays down until they let it go.
    pub fn chord(&self, keys: &[u16]) {
        let mut i = lock(&self.inner);
        let t = now();
        let held: Vec<u16> = i.guests.values().filter(|g| !g.paused).flat_map(|g| g.keys.iter().copied()).collect();
        let keys: Vec<u16> = keys.iter().copied().filter(|k| !held.contains(k)).collect();
        if let Some(b) = i.body() {
            keys.iter().for_each(|&k| b.key(t, k as u32, true));
            keys.iter().rev().for_each(|&k| b.key(t, k as u32, false));
            let _ = b.conn.flush();
        }
    }

    /// Characters nobody could type here.
    pub fn untypeable(&self, text: &str) -> String {
        let mut i = lock(&self.inner);
        match i.body() {
            Some(b) => text.chars().filter(|c| !matches!(c, '\n' | '\r' | '\t') && !b.strokes.contains_key(c)).collect(),
            None => String::new(),
        }
    }

    /// Carries out what a page says. Gives the number of its newest event that is done.
    pub fn take(&self, guest: u64, p: Packet) -> u32 {
        let mut i = lock(&self.inner);
        let t = now();
        let g = i.guests.entry(guest).or_default();
        let todo = g.take(t, p);
        let done = g.done;
        let back = std::mem::take(&mut g.paused);
        i.run(guest, t, todo, back);
        let busy = i.roll.is_some() || i.gesture.is_some() || i.guests.values().any(|g| !g.keys.is_empty());
        drop(i);
        if busy {
            self.awake.notify_one();
        }
        done
    }

    /// The page is gone: whatever it held is let go.
    pub fn leave(&self, guest: u64) {
        let mut i = lock(&self.inner);
        if i.roll.as_ref().is_some_and(|r| r.guest == guest) {
            i.roll = None;
        }
        let Some(mut g) = i.guests.remove(&guest) else { return };
        i.let_go(&mut g, true);
    }

    /// The program ends: nothing stays pressed on the desktop.
    pub fn end(&self) {
        let all: Vec<u64> = lock(&self.inner).guests.keys().copied().collect();
        all.into_iter().for_each(|g| self.leave(g));
    }

    /// What goes on by itself. Gives how long it can rest, or None: until somebody does something.
    fn beat(&self) -> Option<Duration> {
        let mut i = lock(&self.inner);
        let t = now();
        let mut wait = f64::INFINITY;
        if let Some(mut r) = i.roll.take() {
            let dt = (t - r.at).clamp(0.0, 100.0);
            let by = SLOWER.powf(dt);
            // the way made while slowing down evenly
            let way = (by - 1.0) / SLOWER.ln();
            i.scroll(t, r.speed.0 * way, r.speed.1 * way);
            (r.speed, r.at) = ((r.speed.0 * by, r.speed.1 * by), t);
            if r.speed.0.hypot(r.speed.1) > 0.03 {
                wait = STEP;
                i.roll = Some(r);
            }
        }
        if i.gesture.as_ref().is_some_and(|g| g.kept != (0.0, 0.0)) {
            i.wake(t);
            wait = APART;
        } else if let Some(g) = &i.gesture && i.roll.is_none() {
            let left = g.last + LEFT - t;
            if left <= 0.0 { i.finish() } else { wait = wait.min(left + 1.0) }
        }
        let mut silent = Vec::new();
        for (id, g) in i.guests.iter().filter(|(_, g)| !g.keys.is_empty() && !g.paused) {
            let left = g.heard + SILENCE - t;
            if left <= 0.0 { silent.push(*id) } else { wait = wait.min(left + 1.0) }
        }
        for id in silent {
            let mut g = i.guests.remove(&id).expect("just seen");
            i.let_go(&mut g, false);
            g.paused = true;
            i.guests.insert(id, g);
        }
        if let Some(b) = &i.body {
            let _ = b.conn.flush();
        }
        (wait < f64::INFINITY).then(|| Duration::from_secs_f64(wait / 1e3))
    }
}

impl Inner {
    /// The connection, made anew if it broke.
    fn body(&mut self) -> Option<&mut Body> {
        if let Some(b) = &mut self.body && let Err(e) = b.listen() {
            eprintln!("input: the desktop is gone: {e:#}");
            session::forget();
            self.body = None;
        }
        if self.body.is_none() && now() >= self.again {
            match Body::open() {
                Ok(b) => {
                    self.body = Some(b);
                    self.why.clear();
                }
                Err(e) => {
                    self.again = now() + 500.0;
                    let why = format!("{e:#}");
                    if why != self.why {
                        eprintln!("input: {why}");
                        self.why = why;
                    }
                }
            }
        }
        self.body.as_mut()
    }

    fn pointer(&mut self) -> Option<ZwlrVirtualPointerV1> {
        self.body.as_mut()?.pointer(&self.aim)
    }

    fn run(&mut self, guest: u64, t: f64, todo: super::packet::Todo, back: bool) {
        if self.body().is_none() {
            return;
        }
        if back {
            // the page speaks again: what it still holds goes down again
            let keys = self.guests[&guest].keys.clone();
            let b = self.body.as_mut().expect("looked at above");
            keys.iter().for_each(|&k| b.key(t, k as u32, true));
        }
        for (at, act) in todo.acts {
            self.act(guest, at, act);
        }
        if let Some(p) = todo.pointer && Some(p) != self.place {
            self.go(t, p);
        }
        if let Some((x, y)) = todo.scroll {
            self.roll = None;
            self.scroll(t, x, y);
        }
        if let Some(b) = &self.body && let Err(e) = b.conn.flush() {
            eprintln!("input: {e}");
        }
    }

    fn go(&mut self, t: f64, p: (u16, u16)) {
        self.finish();
        let Some(pointer) = self.pointer() else { return };
        (self.place, self.moved) = (Some(p), now());
        pointer.motion_absolute(ms(t), p.0 as u32, p.1 as u32, WHOLE, WHOLE);
        pointer.frame();
    }

    fn scroll(&mut self, t: f64, x: f64, y: f64) {
        if (x, y) == (0.0, 0.0) {
            return;
        }
        if self.under.is_new(self.place) {
            self.finish();
            self.under.begin(self.place);
        }
        let first = self.under.way().first;
        let new = self.gesture.is_none();
        let g = self.gesture.get_or_insert(Gesture { small: first, ..Default::default() });
        (g.axes, g.last) = ([g.axes[0] || y != 0.0, g.axes[1] || x != 0.0], now());
        if g.small == 0 && g.kept == (0.0, 0.0) {
            return self.push(t, x, y);
        }
        g.kept = (g.kept.0 + x, g.kept.1 + y);
        if new {
            self.wake(t);
        }
    }

    /// The next small step, and after the last one what waited for them.
    fn wake(&mut self, t: f64) {
        let Some(g) = &mut self.gesture else { return };
        let (x, y) = g.kept;
        if g.small == 0 {
            g.kept = (0.0, 0.0);
            return self.push(t, x, y);
        }
        g.small -= 1;
        // (a whole unit each, or it would take them for a mouse's wheel)
        let step = if x.abs() > y.abs() { (x.signum(), 0.0) } else { (0.0, y.signum()) };
        if g.small == 0 {
            // (that one counts already)
            g.kept = (x - step.0, y - step.1);
        }
        // (each at another time, or it would skip them)
        let t = t - g.small as f64;
        self.push(t, step.0, step.1);
    }

    fn push(&mut self, t: f64, x: f64, y: f64) {
        let (x, y) = self.under.share(x, y);
        let source = if self.under.way().finger { AxisSource::Finger } else { AxisSource::Continuous };
        let Some(pointer) = self.pointer() else { return };
        for (axis, v) in [(Axis::VerticalScroll, y), (Axis::HorizontalScroll, x)] {
            if v != 0.0 {
                pointer.axis(ms(t), axis, v);
                pointer.axis_source(source);
            }
        }
        pointer.frame();
    }

    /// Tells the program that the fingers have left, and had rested for a while before that: some would let things roll on
    /// by themselves otherwise. We do that here, in the same way for all.
    fn finish(&mut self) {
        let Some(g) = self.gesture.take() else { return };
        if g.kept != (0.0, 0.0) {
            self.push(now(), g.kept.0, g.kept.1);
        }
        if !self.under.way().finger {
            return;
        }
        let Some(pointer) = self.pointer() else { return };
        for (axis, used) in [Axis::VerticalScroll, Axis::HorizontalScroll].into_iter().zip(g.axes) {
            if used {
                pointer.axis_stop(ms(now()) + LEFT as u32, axis);
                pointer.axis_source(AxisSource::Finger);
            }
        }
        pointer.frame();
        self.under.over();
    }

    fn act(&mut self, guest: u64, t: f64, act: Act) {
        let g = self.guests.get_mut(&guest).expect("it speaks");
        match act {
            Act::Down(k) if k > 0 && k < 700 => {
                if !g.keys.contains(&k) {
                    g.keys.push(k);
                    self.body.as_mut().expect("looked at before").key(t, k as u32, true);
                }
            }
            Act::Up(k) => {
                if let Some(i) = g.keys.iter().position(|h| *h == k) {
                    g.keys.remove(i);
                    self.body.as_mut().expect("looked at before").key(t, k as u32, false);
                }
            }
            Act::Down(_) => {}
            Act::Text(s) => self.body.as_mut().expect("looked at before").text(t, &s),
            Act::Press(b, p) | Act::Release(b, p) => {
                let down = matches!(act, Act::Press(..));
                let held = g.buttons.contains(&b);
                if b > 4 || held == down {
                    return;
                }
                if down { g.buttons.push(b) } else { g.buttons.retain(|h| *h != b) }
                if down {
                    self.roll = None;
                }
                if Some(p) != self.place {
                    self.go(t, p);
                }
                self.finish();
                self.button(t, b, down);
            }
            Act::Wheel(x, y) => {
                self.roll = None;
                self.finish();
                let Some(pointer) = self.pointer() else { return };
                for (axis, n) in [(Axis::VerticalScroll, y), (Axis::HorizontalScroll, x)] {
                    if n != 0 {
                        pointer.axis_discrete(ms(t), axis, n as f64 * 15.0, n as i32);
                        pointer.axis_source(AxisSource::Wheel);
                    }
                }
                pointer.frame();
            }
            Act::Fling(x, y) => self.roll = (x.hypot(y) > 0.05).then(|| Roll { guest, speed: (x as f64, y as f64), at: now() }),
            Act::Stop => self.roll = None,
            Act::AllUp => {
                let mut g = std::mem::take(g);
                self.let_go(&mut g, true);
                self.guests.insert(guest, g);
            }
        }
    }

    fn button(&mut self, t: f64, b: u8, down: bool) {
        let Some(pointer) = self.pointer() else { return };
        let code = [0x110, 0x112, 0x111, 0x113, 0x114][b as usize];
        pointer.button(ms(t), code, if down { ButtonState::Pressed } else { ButtonState::Released });
        pointer.frame();
    }

    /// Lets go of everything a page holds (unless another one holds it, too). `all`: buttons as well, and for good.
    fn let_go(&mut self, g: &mut Guest, all: bool) {
        let others: HashSet<u16> = self.guests.values().filter(|o| !o.paused).flat_map(|o| o.keys.iter().copied()).collect();
        let t = now();
        if let Some(b) = &mut self.body && !g.paused {
            g.keys.iter().filter(|k| !others.contains(k)).for_each(|&k| b.key(t, k as u32, false));
        }
        if all {
            g.keys.clear();
            g.paused = false;
            for b in std::mem::take(&mut g.buttons) {
                self.button(t, b, false);
            }
        }
        if let Some(b) = &self.body {
            let _ = b.conn.flush();
        }
    }
}

impl Outputs {
    fn add(&mut self, registry: &WlRegistry, global: u32, version: u32, qh: &QueueHandle<Outputs>) {
        self.all.push((global, registry.bind(global, version.min(4), qh, global), String::new()));
        self.changed = true;
    }

    fn named(&self, name: &Option<String>) -> Option<&WlOutput> {
        self.all.iter().find(|o| Some(&o.2) == name.as_ref()).map(|o| &o.1)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Outputs {
    fn event(s: &mut Self, r: &WlRegistry, e: wl_registry::Event, _: &GlobalListContents, _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_registry::Event::Global { name, interface, version } if interface == WlOutput::interface().name => s.add(r, name, version, qh),
            wl_registry::Event::GlobalRemove { name } if s.all.iter().any(|o| o.0 == name) => {
                s.all.retain(|o| o.0 != name);
                s.changed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Outputs {
    fn event(s: &mut Self, _: &WlOutput, e: wl_output::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = e && let Some(o) = s.all.iter_mut().find(|o| o.0 == *global) {
            o.2 = name;
        }
    }
}

delegate_noop!(Outputs: ignore WlSeat);
delegate_noop!(Outputs: ZwlrVirtualPointerManagerV1);
delegate_noop!(Outputs: ZwlrVirtualPointerV1);
delegate_noop!(Outputs: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Outputs: ZwpVirtualKeyboardV1);

