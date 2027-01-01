//! What a page says about fingers, mouse and keys. Packets may get lost or come in the wrong order: each one tells where
//! the pointer is now and how far was scrolled altogether, and repeats every event until it is confirmed.

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// a key by its place (the kernel's code)
    Down(u16),
    Up(u16),
    /// characters, wherever they lie
    Text(String),
    /// 0 left, 1 middle, 2 right, 3 back, 4 forward; where (of 65535 in each direction)
    Press(u8, (u16, u16)),
    Release(u8, (u16, u16)),
    /// clicks of a mouse wheel
    Wheel(i8, i8),
    /// the fingers let go while scrolling this fast, in units of the desktop a millisecond
    Fling(f32, f32),
    /// a finger came down again: whatever still rolls stops
    Stop,
    AllUp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: u32,
    /// the page's clock, in milliseconds
    pub at: u32,
    pub act: Act,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Packet {
    pub n: u32,
    pub at: u32,
    pub pointer: Option<(u16, u16)>,
    /// how far two fingers moved things since the page was opened, in 1/16 of the desktop's units
    pub scrolled: Option<(i32, i32)>,
    pub events: Vec<Event>,
}

struct Cut<'a>(&'a [u8]);

impl Cut<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (a, b) = self.0.split_first_chunk::<N>()?;
        self.0 = b;
        Some(*a)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn place(&mut self) -> Option<(u16, u16)> {
        Some((self.u16()?, self.u16()?))
    }

    fn text(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        String::from_utf8(a.to_vec()).ok()
    }
}

impl Packet {
    /// Without the first byte, which says that it is one. None: nothing of our page's.
    pub fn read(data: &[u8]) -> Option<Packet> {
        let mut c = Cut(data);
        let (n, at, flags) = (c.u32()?, c.u32()?, c.u8()?);
        let pointer = if flags & 1 != 0 { Some(c.place()?) } else { None };
        let scrolled = if flags & 2 != 0 { Some((c.u32()? as i32, c.u32()? as i32)) } else { None };
        let mut events = Vec::new();
        while !c.0.is_empty() {
            let (id, at, kind) = (c.u32()?, c.u32()?, c.u8()?);
            let act = match kind {
                1 => Act::Down(c.u16()?),
                2 => Act::Up(c.u16()?),
                3 => Act::Text(c.text()?),
                4 => Act::Press(c.u8()?, c.place()?),
                5 => Act::Release(c.u8()?, c.place()?),
                6 => Act::Wheel(c.u8()? as i8, c.u8()? as i8),
                7 => {
                    let (x, y) = (f32::from_bits(c.u32()?), f32::from_bits(c.u32()?));
                    if !x.is_finite() || !y.is_finite() {
                        return None;
                    }
                    Act::Fling(x.clamp(-60.0, 60.0), y.clamp(-60.0, 60.0))
                }
                8 => Act::Stop,
                9 => Act::AllUp,
                _ => return None,
            };
            events.push(Event { id, at, act });
        }
        Some(Packet { n, at, pointer, scrolled, events })
    }

    /// What a page writes: for the tests and for those who steer the desktop from a terminal.
    pub fn write(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend(self.n.to_le_bytes());
        o.extend(self.at.to_le_bytes());
        o.push(self.pointer.is_some() as u8 | (self.scrolled.is_some() as u8) << 1);
        let place = |o: &mut Vec<u8>, p: (u16, u16)| o.extend([p.0.to_le_bytes(), p.1.to_le_bytes()].concat());
        if let Some(p) = self.pointer {
            place(&mut o, p);
        }
        if let Some((x, y)) = self.scrolled {
            o.extend([x.to_le_bytes(), y.to_le_bytes()].concat());
        }
        for e in &self.events {
            o.extend(e.id.to_le_bytes());
            o.extend(e.at.to_le_bytes());
            match &e.act {
                Act::Down(k) => o.extend([&[1][..], &k.to_le_bytes()].concat()),
                Act::Up(k) => o.extend([&[2][..], &k.to_le_bytes()].concat()),
                Act::Text(t) => o.extend([&[3][..], &(t.len() as u16).to_le_bytes(), t.as_bytes()].concat()),
                Act::Press(b, p) | Act::Release(b, p) => {
                    o.extend([if matches!(e.act, Act::Press(..)) { 4 } else { 5 }, *b]);
                    place(&mut o, *p);
                }
                Act::Wheel(x, y) => o.extend([6, *x as u8, *y as u8]),
                Act::Fling(x, y) => o.extend([&[7][..], &x.to_le_bytes(), &y.to_le_bytes()].concat()),
                Act::Stop => o.push(8),
                Act::AllUp => o.push(9),
            }
        }
        o
    }
}

/// What is known of one page: what of it was carried out already.
#[derive(Default, Debug)]
pub struct Guest {
    last: Option<u32>,
    /// the newest event that was carried out
    pub done: u32,
    scrolled: Option<(i32, i32)>,
    pub keys: Vec<u16>,
    pub buttons: Vec<u8>,
    /// the keys were let go because the page fell silent
    pub paused: bool,
    /// our clock minus the page's, at the quickest packet of late
    offset: Option<f64>,
    pub heard: f64,
}

/// What is left to do of a packet.
#[derive(Debug, Default, PartialEq)]
pub struct Todo {
    pub acts: Vec<(f64, Act)>,
    pub pointer: Option<(u16, u16)>,
    /// how much further was scrolled, in units of the desktop
    pub scroll: Option<(f64, f64)>,
}

impl Guest {
    pub fn take(&mut self, now: f64, p: Packet) -> Todo {
        self.heard = now;
        // The spacing of things is the page's, not that of their arrival: a double click stays one on a shaky line.
        let here = now - p.at as f64;
        let offset = self.offset.map_or(here, |o| if here < o { here } else { o + (here - o) * 0.002 });
        self.offset = Some(offset);
        let mut todo = Todo::default();
        for e in p.events {
            if e.id.wrapping_sub(self.done) as i32 <= 0 {
                continue;
            }
            self.done = e.id;
            todo.acts.push(((e.at as f64 + offset).min(now), e.act));
        }
        if self.last.is_some_and(|l| p.n.wrapping_sub(l) as i32 <= 0) {
            return todo;            // overtaken by a newer one, which knew better where things are
        }
        self.last = Some(p.n);
        todo.pointer = p.pointer;
        if let Some(s) = p.scrolled {
            let (x, y) = self.scrolled.unwrap_or((0, 0));
            let by = (s.0.wrapping_sub(x), s.1.wrapping_sub(y));
            self.scrolled = Some(s);
            if by != (0, 0) {
                todo.scroll = Some((by.0 as f64 / 16.0, by.1 as f64 / 16.0));
            }
        }
        todo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: u32, act: Act) -> Event {
        Event { id, at: id * 10, act }
    }

    #[test]
    fn there_and_back() {
        let p = Packet {
            n: 7, at: 123456, pointer: Some((1, 65535)), scrolled: Some((-5, 70000)),
            events: vec![ev(1, Act::Down(30)), ev(2, Act::Up(30)), ev(3, Act::Text("Привет €".into())), ev(4, Act::Press(0, (5, 6))), ev(5, Act::Release(2, (7, 8))),
                ev(6, Act::Wheel(-1, 2)), ev(7, Act::Fling(1.5, -2.0)), ev(8, Act::Stop), ev(9, Act::AllUp)],
        };
        let w = p.write();
        assert_eq!(Packet::read(&w), Some(p));
        // cut off anywhere, or with nonsense in it: no crash, nothing half done
        for n in 0..w.len() {
            if let Some(q) = Packet::read(&w[..n]) {
                assert!(q.events.len() < 9);
            }
        }
        let mut x = 1u32;
        for _ in 0..20_000 {
            let mut b = w.clone();
            for _ in 0..3 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (x >> 8) as usize % b.len();
                b[i] = x as u8;
            }
            Packet::read(&b);
        }
    }

    #[test]
    fn lost_and_late_packets() {
        let mut g = Guest::default();
        let packet = |n, pointer, scrolled, events| Packet { n, at: n * 10, pointer: Some(pointer), scrolled: Some(scrolled), events };
        let t = g.take(1000.0, packet(1, (10, 10), (0, 0), vec![ev(1, Act::Down(30))]));
        assert_eq!((t.acts.len(), t.pointer, t.scroll), (1, Some((10, 10)), None));
        // packet 2 is lost, 3 repeats what was in it
        let t = g.take(1020.0, packet(3, (30, 30), (32, 0), vec![ev(1, Act::Down(30)), ev(2, Act::Up(30)), ev(3, Act::Down(31))]));
        assert_eq!(t.acts.iter().map(|a| a.1.clone()).collect::<Vec<_>>(), [Act::Up(30), Act::Down(31)]);
        assert_eq!(t.scroll, Some((2.0, 0.0)));
        // 2 comes after all: nothing of it is new
        assert_eq!(g.take(1030.0, packet(2, (20, 20), (16, 0), vec![ev(1, Act::Down(30)), ev(2, Act::Up(30))])), Todo::default());
        assert_eq!(g.done, 3);
    }

    #[test]
    fn a_double_click_keeps_its_rhythm() {
        let mut g = Guest::default();
        let one = |n: u32, at| Packet { n, at, events: vec![Event { id: n, at, act: Act::Press(0, (0, 0)) }], ..Packet::default() };
        let a = g.take(5000.0, one(1, 100)).acts[0].0;
        let b = g.take(5600.0, one(2, 300)).acts[0].0;      // 400 ms late
        assert!((b - a - 200.0).abs() < 2.0, "{}", b - a);
    }
}
