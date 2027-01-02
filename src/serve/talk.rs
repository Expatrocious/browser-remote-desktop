//! The conversation with one page. The same messages go over a WebSocket or over WebTransport, whichever is there; the
//! first byte says what a message is. Small things overtake pictures; pictures go out in pieces, and only as many as the
//! line can carry without anything piling up in it.

use super::line::{Arrived, Line, PIECE};
use super::{House, wish, ws};
use crate::input::packet::Packet;
use crate::screen::desk::{Ask, Event};
use crate::screen::shape::Shape;
use crate::screen::codec::Codec;
use crate::screen::viewer::Picture;
use crate::session::now;
use crate::sound;
use crate::util::lock;
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::Notify;

/// What the first byte of a message means, from us to the page,
pub mod to_page {
    pub const PICTURE: u8 = 1;
    pub const PING: u8 = 2;
    pub const POINTER: u8 = 3;
    pub const SOUND: u8 = 4;
    pub const WORDS: u8 = 5;
    pub const SHAPE: u8 = 6;
    /// words that belong between two pictures
    pub const FILM: u8 = 7;
    pub const DONE: u8 = 8;
}

/// and from the page to us.
pub mod from_page {
    pub const INPUT: u8 = 1;
    pub const PONG: u8 = 2;
    pub const ARRIVED: u8 = 3;
    pub const WORDS: u8 = 5;
}

pub const FIRST: u8 = 1;
pub const LAST: u8 = 2;
pub const KEY: u8 = 4;
pub const STEP: u8 = 8;

/// A page that says nothing for so long is gone, whatever its connection looks like.
const GONE: f64 = 40_000.0;

/// So long after its own last movement a page is not told where the pointer is: what it sent is still on its way.
const SETTLED: f64 = 150.0;

/// Where the pointer is, and where the page thinks it is.
struct Place {
    real: Option<(u16, u16)>,
    believed: Option<(u16, u16)>,
    moved: f64,
}

/// What the second byte of a piece of sound says: plain numbers and not Opus; it is quiet from here on; the packet before
/// comes first, for lines that lose some.
pub const PLAIN: u8 = 1;
pub const QUIET: u8 = 2;
pub const TWICE: u8 = 4;
/// More sound than this (in packets of 20 ms) never waits for a line: what is late is of no use.
const WAITING: usize = 12;

/// What is on its way out.
pub enum Out {
    /// `loose`: may get lost rather than hold up what comes after it
    Small { data: Vec<u8>, loose: bool },
    Piece(Vec<u8>),
}

#[derive(Default)]
struct Queue {
    small: VecDeque<(Vec<u8>, bool)>,
    /// with how many bytes of it are picture
    big: VecDeque<(Vec<u8>, usize)>,
    unsent: u64,
    number: u32,
    film: u8,
}

/// One of the connections a conversation goes over.
#[derive(Default)]
pub struct Way {
    bell: Notify,
    pieces: Notify,
    off: AtomicBool,
    /// it may lose what is marked as loose, rather than hold up everything after it
    loose: bool,
}

pub struct Talk {
    pub id: u64,
    pub session: String,
    pub line: Arc<Mutex<Line>>,
    queue: Mutex<Queue>,
    way: Mutex<Arc<Way>>,
    heard: AtomicU64,
    /// the number of the newest event of the page that was carried out
    pub mark: Arc<AtomicU32>,
    pub joined: AtomicBool,
    /// 0: wants no sound, 1: as Opus, 2: as plain numbers
    pub hears: AtomicU8,
    before: Mutex<Vec<u8>>,
    codec: Mutex<&'static str>,
    pub over: Notify,
    began: f64,
    last_picture: AtomicU32,
    last_input: AtomicU32,
    place: Mutex<Place>,
    /// the pointer shapes whose picture the page already has
    shapes: Mutex<HashSet<u32>>,
}

impl Talk {
    pub fn new(id: u64, session: String) -> Talk {
        Talk {
            id, session, line: Arc::new(Mutex::new(Line::new(None))), queue: Mutex::default(), way: Mutex::default(), heard: AtomicU64::new(now() as u64),
            mark: Arc::default(), joined: AtomicBool::new(false), hears: AtomicU8::new(0), before: Mutex::default(), codec: Mutex::new(""), over: Notify::new(), began: now(),
            last_picture: AtomicU32::new(0), last_input: AtomicU32::new(0), shapes: Mutex::default(),
            place: Mutex::new(Place { real: None, believed: None, moved: f64::NEG_INFINITY }),
        }
    }

    fn ring(&self) {
        let way = lock(&self.way);
        way.bell.notify_one();
        way.pieces.notify_one();
    }

    /// From now on everything goes this way; the one before gets nothing more.
    pub fn take_over(&self, loose: bool) -> Arc<Way> {
        let new = Arc::new(Way { loose, ..Way::default() });
        let old = std::mem::replace(&mut *lock(&self.way), new.clone());
        old.off.store(true, Relaxed);
        old.bell.notify_one();
        self.ring();
        new
    }

    pub fn is_on(&self, way: &Arc<Way>) -> bool {
        !way.off.load(Relaxed)
    }

    pub fn small(&self, data: Vec<u8>, loose: bool) {
        let mut q = lock(&self.queue);
        // nobody takes them any more: the page is asleep or gone
        if q.small.len() > 4000 {
            return;
        }
        q.small.push_back((data, loose));
        drop(q);
        self.ring();
    }

    pub fn words(&self, v: &Value) {
        self.small([&[to_page::WORDS][..], v.to_string().as_bytes()].concat(), false);
    }

    /// It shows the desktop, or is about to.
    pub fn sees(&self) -> bool {
        self.joined.load(Relaxed)
    }

    pub fn about(&self) -> Value {
        let l = lock(&self.line);
        json!({ "id": self.id, "way": if lock(&self.way).loose { "direct" } else { "through the web server" }, "codec": *lock(&self.codec), "trip": l.trip(), "rate": l.rate() * 8.0 / 1000.0,
            "sound": self.hears.load(Relaxed) > 0, "minutes": ((now() - self.began) / 60_000.0) as u32 })
    }

    pub fn sound(&self, n: u32, p: &sound::Packet) {
        let plain = match self.hears.load(Relaxed) {
            0 => return,
            how => how == 2,
        };
        let mut d = vec![to_page::SOUND, if plain { PLAIN } else { 0 } | if p.opus.is_empty() { QUIET } else { 0 }];
        d.extend(n.to_le_bytes());
        if plain {
            d.extend(p.pcm.iter().flat_map(|v| v.to_le_bytes()));
        } else {
            let mut before = lock(&self.before);
            if lock(&self.way).loose && !p.opus.is_empty() {
                d[1] |= TWICE;
                d.extend((before.len() as u16).to_le_bytes());
                d.extend_from_slice(&before);
            }
            *before = p.opus.to_vec();
            d.extend_from_slice(p.opus);
        }
        let mut q = lock(&self.queue);
        let late = q.small.iter().filter(|m| m.0[0] == to_page::SOUND).count().saturating_sub(WAITING);
        for _ in 0..late {
            if let Some(i) = q.small.iter().position(|m| m.0[0] == to_page::SOUND) {
                q.small.remove(i);
            }
        }
        drop(q);
        self.small(d, true);
    }

    /// The pointer looks like this from now on.
    pub fn shape(&self, s: &Shape) {
        let new = lock(&self.shapes).insert(s.id);
        let mut d = vec![to_page::SHAPE];
        d.extend(s.id.to_le_bytes());
        // (the highest bit: it is the one over text)
        for v in [s.w as u16, s.h as u16, s.hot.0 as i16 as u16, s.hot.1 as i16 as u16, s.nominal as u16 & 0x7fff | (s.text as u16) << 15] {
            d.extend(v.to_le_bytes());
        }
        if new {
            d.extend(s.png());
        }
        self.small(d, false);
    }

    /// The pointer is there on the desktop.
    pub fn pointer_is(&self, at: Option<(u16, u16)>) {
        lock(&self.place).real = at;
        self.correct();
    }

    /// Tells the page where the pointer is if it isn't where the page left it: somebody else or a program moved it.
    fn correct(&self) {
        let mut p = lock(&self.place);
        if now() - p.moved < SETTLED {
            return;             // (looked at again a little later, see `beat`)
        }
        let same = match (p.real, p.believed) {
            // (the desktop only tells whole units)
            (Some(a), Some(b)) => a.0.abs_diff(b.0) < 50 && a.1.abs_diff(b.1) < 50,
            (a, b) => a == b,
        };
        if !same {
            p.believed = p.real;
            let (x, y) = p.real.unwrap_or_default();
            self.small([&[to_page::POINTER][..], &x.to_le_bytes(), &y.to_le_bytes(), &[p.real.is_some() as u8]].concat(), false);
        }
    }

    /// Cuts a picture into pieces and puts them in line. Called from the thread of the screen.
    fn picture(&self, p: Picture, mark: u32) {
        let mut q = lock(&self.queue);
        let total = p.data.len();
        let film = q.film;
        let mut at = 0;
        loop {
            let n = (total - at).min(PIECE);
            let (first, last) = (at == 0, at + n == total);
            let mut d = Vec::with_capacity(n + 24);
            d.push(to_page::PICTURE);
            d.push(if first { FIRST } else { 0 } | if last { LAST } else { 0 } | if p.key { KEY } else { 0 } | if p.step { STEP } else { 0 });
            d.extend(q.number.to_le_bytes());
            q.number = q.number.wrapping_add(1);
            if first {
                d.extend([film, p.q]);
                d.extend(mark.to_le_bytes());
                d.extend((((now() - self.began) * 10.0) as u32).to_le_bytes());
                d.extend([(p.looked * 10.0).min(255.0) as u8, (p.made * 4.0).min(255.0) as u8]);
                d.extend((total as u32).to_le_bytes());
            }
            d.extend_from_slice(&p.data[at..at + n]);
            q.big.push_back((d, n));
            at += n;
            if last {
                break;
            }
        }
        q.unsent += total as u64;
        drop(q);
        self.last_picture.store(now() as u32, Relaxed);
        self.ring();
    }

    fn film(&self, mut about: Value) {
        let mut q = lock(&self.queue);
        q.film = q.film.wrapping_add(1);
        about["film"] = q.film.into();
        let d = [&[to_page::FILM][..], &q.number.to_le_bytes(), about.to_string().as_bytes()].concat();
        q.number = q.number.wrapping_add(1);
        q.big.push_back((d, 0));
        drop(q);
        self.ring();
    }

    /// The next small message to send over this way.
    pub fn next_small(&self, way: &Arc<Way>) -> Option<Out> {
        if !self.is_on(way) {
            return None;
        }
        lock(&self.queue).small.pop_front().map(|(data, loose)| Out::Small { data, loose })
    }

    /// The next piece of a picture, if the line has room for it.
    pub fn next_piece(&self, way: &Arc<Way>) -> Option<Vec<u8>> {
        if !self.is_on(way) {
            return None;
        }
        let mut q = lock(&self.queue);
        q.big.front()?;
        if !lock(&self.line).open(q.unsent) {
            return None;
        }
        let (data, n) = q.big.pop_front()?;
        q.unsent -= n as u64;
        Some(data)
    }

    /// What goes next over a way on which everything goes one behind the other.
    pub fn next(&self, way: &Arc<Way>) -> Option<Out> {
        self.next_small(way).or_else(|| self.next_piece(way).map(Out::Piece))
    }

    /// There may be something to send.
    pub async fn rung(&self, way: &Arc<Way>) {
        way.bell.notified().await;
    }

    pub async fn rung_piece(&self, way: &Arc<Way>) {
        way.pieces.notified().await;
    }

    /// A message of the page.
    pub fn hear(self: &Arc<Self>, house: &Arc<House>, m: &[u8]) {
        let t = now();
        self.heard.store(t as u64, Relaxed);
        let Some((&kind, rest)) = m.split_first() else { return };
        match kind {
            from_page::INPUT => {
                let Some(p) = Packet::read(rest) else { return };
                let events = !p.events.is_empty();
                house.desk.touched();
                if let Some(at) = p.pointer {
                    let mut l = lock(&self.place);
                    if l.believed != Some(at) {
                        (l.believed, l.moved) = (Some(at), t);
                    }
                }
                self.last_input.store(t as u32, Relaxed);
                let done = house.hands.take(self.id, p);
                self.mark.store(done, Relaxed);
                if events {
                    self.small([&[to_page::DONE][..], &done.to_le_bytes()].concat(), true);
                }
            }
            from_page::PONG => {
                if let Some((at, _)) = rest.split_first_chunk::<4>() {
                    // (the stamp has steps of a tenth of a millisecond and starts over after days)
                    let gone = ((t * 10.0) as u64 as u32).wrapping_sub(u32::from_le_bytes(*at)) as f64 / 10.0;
                    let mut l = lock(&self.line);
                    l.trip_was(t, t - gone);
                    // (and how much of the pictures is there, should the message about that have got lost)
                    if let Some(total) = rest[4..].first_chunk::<8>() && l.there(t, f64::from_le_bytes(*total) as u64) {
                        drop(l);
                        self.ring();
                        house.desk.nudge();
                    }
                }
            }
            from_page::ARRIVED if rest.len() >= 17 => {
                let f = |r: std::ops::Range<usize>| -> [u8; 4] { rest[r].try_into().expect("four bytes") };
                let total = f64::from_le_bytes(rest[..8].try_into().expect("eight bytes"));
                let a = Arrived { total: total as u64, rest: u32::from_le_bytes(f(8..12)), took: f32::from_le_bytes(f(12..16)) };
                let mut l = lock(&self.line);
                l.arrived(t, a);
                l.behind(rest[16]);
                drop(l);
                self.ring();
                house.desk.nudge();
            }
            from_page::WORDS => {
                let Ok(v) = serde_json::from_slice::<Value>(rest) else { return };
                if v["do"] == "hello" {
                    self.join(house, &v);
                } else {
                    wish::carry_out(house.clone(), self.clone(), v);
                }
            }
            _ => {}
        }
    }

    /// The page has said what it can show: from here on it gets pictures.
    fn join(self: &Arc<Self>, house: &Arc<House>, hello: &Value) {
        if self.joined.swap(true, Relaxed) {
            return;
        }
        *lock(&self.line) = Line::new(hello["rate"].as_f64().map(|r| r as f32));
        let codec = codec(&hello["codecs"]);
        let talk = self.clone();
        let out = Box::new(move |e: Event| match e {
            Event::Picture(p, mark) => talk.picture(p, mark),
            Event::Screen { monitor, codec } => {
                *lock(&talk.codec) = codec.name();
                talk.film(json!({
                    "k": "film", "codec": codec.name(), "w": monitor.size.0, "h": monitor.size.1, "monitor": monitor.name,
                    "scale": monitor.size.0 as f64 / (monitor.logical.0 as f64).max(1.0),
                }))
            }
            Event::Trouble(why) => talk.words(&json!({ "k": "trouble", "why": why })),
        });
        house.desk.ask(Ask::Join { id: self.id, codec, line: self.line.clone(), mark: self.mark.clone(), out });
        if hello["saver"] == true {
            house.desk.ask(Ask::Saver(self.id, true));
        }
        house.joined(self);
    }

    /// Pings (so that both sides know the line, and the way there stays warm), and a look whether anybody is still there.
    pub async fn beat(&self, house: &House) {
        let mut looked = now();
        loop {
            let t = now();
            if t - self.heard.load(Relaxed) as f64 > GONE {
                return;
            }
            if t - looked > 5000.0 {
                looked = t;
                if !house.door.alive(&self.session) {
                    self.words(&json!({ "k": "bye" }));
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    return;
                }
            }
            let (trip, rate) = { let l = lock(&self.line); (l.trip().min(6000.0), l.rate()) };
            let mut d = vec![to_page::PING];
            d.extend(((t * 10.0) as u64 as u32).to_le_bytes());
            d.extend(((trip * 10.0) as u16).to_le_bytes());
            d.extend(((rate / 10.0) as u16).to_le_bytes());
            self.small(d, true);
            // While something goes on, something is sent every tenth of a second: after a fifth of one without anything,
            // a TCP connection forgets how much the line carries and starts small again.
            let since = |a: &AtomicU32| (t as u32).wrapping_sub(a.load(Relaxed));
            self.correct();
            let busy = since(&self.last_input) < 15_000 || since(&self.last_picture) < 3_000;
            tokio::time::sleep(Duration::from_millis(if busy { 100 } else { 1000 })).await;
        }
    }
}

/// The first kind of picture the page names that we can make.
pub fn codec(names: &Value) -> Codec {
    names.as_array().into_iter().flatten().filter_map(|n| Codec::named(n.as_str()?)).find(|c| c.works()).unwrap_or(Codec::H264)
}

/// A conversation over a WebSocket, from its beginning to its end.
pub async fn over_websocket<S: AsyncRead + AsyncWrite + Unpin>(house: Arc<House>, io: S, session: String) {
    let (r, mut w) = tokio::io::split(io);
    let talk = house.begin(session);
    let way = talk.take_over(false);
    let hear = async {
        let mut reader = ws::Reader::new(r);
        loop {
            match reader.next().await {
                Ok(ws::Message::Bytes(b)) => talk.hear(&house, &b),
                Ok(ws::Message::Text(_) | ws::Message::Pong | ws::Message::Ping(_)) => {}
                Ok(ws::Message::Close) | Err(_) => return,
            }
        }
    };
    let say = async {
        let mut buf = Vec::with_capacity(64 * 1024);
        loop {
            buf.clear();
            while let Some(m) = talk.next(&way) {
                let (d, piece) = match m {
                    Out::Small { data, .. } => (data, false),
                    Out::Piece(data) => (data, true),
                };
                ws::put(&mut buf, ws::BYTES, &[&d]);
                if piece {
                    break;          // then look again whether something small came meanwhile
                }
            }
            if buf.is_empty() && !talk.is_on(&way) {
                // the conversation has moved to another way: this was the last word here, and the page closes it
                ws::put(&mut buf, ws::BYTES, &[&[to_page::WORDS], br#"{"k":"over"}"#]);
                let _ = w.write_all(&buf).await;
                std::future::pending::<()>().await;
            }
            if buf.is_empty() {
                talk.rung(&way).await;
            } else if w.write_all(&buf).await.is_err() {
                return;
            }
        }
    };
    // Another way may take over (see quic.rs); this one then only has to stay until the page closes it.
    tokio::select! { _ = hear => {}, _ = say => {}, _ = talk.beat(&house) => {}, _ = talk.over.notified() => {} }
    if talk.is_on(&way) {
        house.end(&talk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(n: usize) -> Picture {
        Picture { data: (0..n).map(|i| i as u8).collect(), key: true, step: false, q: 20, looked: 1.0, made: 5.0 }
    }

    #[test]
    fn small_things_overtake_pictures() {
        let t = Talk::new(1, String::new());
        let way = t.take_over(false);
        lock(&t.line).sent(now(), 20_000);
        t.film(json!({ "w": 1 }));
        t.picture(picture(20_000), 7);
        let Some(Out::Piece(f)) = t.next(&way) else { panic!() };
        assert_eq!((f[0], &f[1..5]), (to_page::FILM, &[0, 0, 0, 0][..]));
        let Some(Out::Piece(p)) = t.next(&way) else { panic!() };
        assert_eq!((p[0], p[1], p[2], p[6], p[7], p[8]), (to_page::PICTURE, FIRST | KEY, 1, 1, 20, 7));
        assert_eq!(p.len(), 22 + PIECE);
        t.small(vec![9], true);
        assert!(matches!(t.next(&way), Some(Out::Small { .. })));
        let Some(Out::Piece(_)) = t.next(&way) else { panic!() };
        let Some(Out::Piece(p)) = t.next(&way) else { panic!() };
        assert_eq!((p[1], p.len()), (LAST | KEY, 6 + 20_000 - 2 * PIECE));
        assert!(t.next(&way).is_none());
        // another way takes over: the first one gets nothing more
        t.small(vec![1], true);
        let other = t.take_over(false);
        assert!(t.next(&way).is_none() && t.next(&other).is_some());
    }

    #[test]
    fn a_full_line_holds_pictures_back_but_not_the_rest() {
        let t = Talk::new(1, String::new());
        let way = t.take_over(false);
        let mut out = 0;
        for _ in 0..40 {
            lock(&t.line).sent(now(), 100_000);
            t.picture(picture(100_000), 0);
        }
        while let Some(Out::Piece(p)) = t.next(&way) {
            out += p.len();
        }
        assert!(out > 100_000 && out < 1_000_000, "{out}");
        t.small(vec![9], false);
        assert!(matches!(t.next(&way), Some(Out::Small { .. })));
        assert!(t.next(&way).is_none());
    }
}
