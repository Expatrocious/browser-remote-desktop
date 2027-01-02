//! What we know of the line to one browser: how much it carries, how long the way is, and when the next picture should
//! leave so that it never waits behind an older one. Pure arithmetic; the tests let it drive pretended lines.

use std::collections::VecDeque;

/// Pictures travel in pieces of this size, so that small urgent things can go in between.
pub const PIECE: usize = 8 * 1024;
/// Making a picture takes about this long: so much before the line is free it can begin.
const LEAD: f64 = 5.0;
/// With more pictures than this waiting to be unpacked, the device is what is slow, not the line.
const MANY: u8 = 3;

struct Flight {
    /// everything sent up to and with this picture
    end: u64,
    at: f64,
    /// when it should be there and we should know of it, if the line is what we think
    due: f64,
}

pub struct Line {
    /// bytes a millisecond
    rate: f64,
    sent: u64,
    there: u64,
    /// when the last byte sent will have passed the narrowest place, by our reckoning
    busy: f64,
    flights: VecDeque<Flight>,
    /// the shortest round trip, of this half minute and of the one before
    trips: (f64, f64),
    turned: f64,
    samples: VecDeque<(f64, f64)>,
    eased: f64,
    /// pictures that are there but not shown yet
    behind: u8,
}

/// What the browser says about a picture that is there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Arrived {
    /// all bytes of pictures it ever got on this connection
    pub total: u64,
    /// how many bytes came after the first piece of this picture, and how many milliseconds that took
    pub rest: u32,
    pub took: f32,
}

impl Line {
    /// `hint`: what the same browser measured the last time, bytes a millisecond.
    pub fn new(hint: Option<f32>) -> Line {
        // (careful: it may be somewhere else by now)
        let rate = hint.filter(|r| r.is_finite()).map_or(3000.0, |r| (r as f64 * 0.6).clamp(1000.0, 10_000.0));
        Line {
            rate, sent: 0, there: 0, busy: 0.0, flights: VecDeque::new(), trips: (f64::MAX, f64::MAX), turned: 0.0,
            samples: VecDeque::new(), eased: 0.0, behind: 0,
        }
    }

    /// Bytes a millisecond.
    pub fn rate(&self) -> f32 {
        self.rate as f32
    }

    /// The shortest way there and back, in milliseconds.
    pub fn trip(&self) -> f64 {
        let t = self.trips.0.min(self.trips.1);
        if t == f64::MAX { 60.0 } else { t }
    }

    pub fn in_flight(&self) -> u64 {
        self.sent - self.there
    }

    /// How much may be on its way at the same time.
    pub fn window(&self) -> u64 {
        (self.rate * (self.trip() + 35.0)) as u64 + 32 * 1024
    }

    pub fn sent(&mut self, now: f64, bytes: usize) {
        self.sent += bytes as u64;
        self.busy = self.busy.max(now) + bytes as f64 / self.rate;
        self.flights.push_back(Flight { end: self.sent, at: now, due: self.busy + self.trip() });
        if self.flights.len() > 4096 {
            self.flights.pop_front();
        }
    }

    /// The answer to a small message sent at `at`.
    pub fn trip_was(&mut self, now: f64, at: f64) {
        let trip = now - at;
        if !(0.0..60_000.0).contains(&trip) {
            return;
        }
        if now - self.turned > 30_000.0 {
            self.trips = (trip, self.trips.0);
            self.turned = now;
        }
        self.trips.0 = self.trips.0.min(trip);
    }

    pub fn arrived(&mut self, now: f64, a: Arrived) {
        if a.total <= self.there || a.total > self.sent {
            return;
        }
        self.there = a.total;
        let mut last = None;
        while self.flights.front().is_some_and(|f| f.end <= a.total) {
            last = self.flights.pop_front();
        }
        // how quickly the pieces of one picture followed each other is what the line carries
        if a.rest >= 12_000 || a.rest >= 4_000 && a.took >= 8.0 {
            let rate = a.rest as f64 / (a.took as f64).max(0.5);
            self.samples.push_back((now, rate.min(200_000.0)));
            while self.samples.len() > 9 || self.samples.front().is_some_and(|s| now - s.0 > 4000.0 && self.samples.len() > 1) {
                self.samples.pop_front();
            }
            let mut s: Vec<f64> = self.samples.iter().map(|s| s.1).collect();
            s.sort_by(f64::total_cmp);
            let middle = s[(s.len() - 1) / 2];
            // up in steps, down at once: a picture too many on a slow line is worse than one that could have been finer
            let goal = middle.min(self.rate * 1.6);
            self.rate = if goal < self.rate { 0.2 * self.rate + 0.8 * goal } else { goal };
            self.rate = self.rate.clamp(100.0, 125_000.0);
        }
        let Some(f) = last else { return };
        self.trip_was(now - (a.took as f64).clamp(0.0, (now - f.at).max(0.0)), f.at);       // of its first piece
        // far later than it should be: something is waiting in line, or the line got slower
        let late = now - f.due;
        if late > 40.0 && late > 0.5 * (f.due - f.at) && now - self.eased > self.trip() + 50.0 {
            self.rate = (self.rate * 0.75).max(100.0);
            self.eased = now;
            self.samples.clear();
        }
        // The last byte that is there passed the narrowest place half a round trip or more ago. What is still on its
        // way passes after it, one behind the other.
        self.busy = now - self.trip() + self.in_flight() as f64 / self.rate;
    }

    /// So much is there, as we hear by the way (and maybe late). Is that news?
    pub fn there(&mut self, now: f64, total: u64) -> bool {
        if total <= self.there || total > self.sent {
            return false;
        }
        self.there = total;
        while self.flights.front().is_some_and(|f| f.end <= total) {
            self.flights.pop_front();
        }
        self.busy = self.busy.min(now + self.in_flight() as f64 / self.rate);
        true
    }

    /// This part of what was sent lately got lost: a narrow place that lets nothing wait, but throws it away.
    pub fn lost(&mut self, part: f64) {
        if part > 0.06 {
            self.rate = (self.rate * (1.0 - part.min(0.3))).max(100.0);
            self.samples.clear();
        }
    }

    /// So many pictures wait for the browser to unpack them.
    pub fn behind(&mut self, n: u8) {
        self.behind = n;
    }

    /// When the next picture should be begun. Infinite: not before we hear from the browser.
    pub fn free_at(&self) -> f64 {
        if self.in_flight() > self.window() || self.behind > MANY && self.in_flight() > 0 { f64::INFINITY } else { self.busy - LEAD }
    }

    /// May another piece go out? (Only so much is on its way that urgent things don't wait long.)
    pub fn open(&self, unsent: u64) -> bool {
        self.in_flight() - unsent.min(self.in_flight()) <= self.window()
    }

    fn bytes(&self, ms: f64, least: usize) -> usize {
        ((self.rate * ms) as usize).max(least)
    }

    pub fn quick(&self) -> usize {
        self.bytes(20.0, 16_000)
    }

    pub fn room(&self) -> usize {
        self.bytes(36.0, 24_000)
    }

    /// For making things sharper: only a little while something is going on, so nothing has to wait behind it.
    pub fn spare(&self, active: bool) -> usize {
        if active { self.bytes(11.0, 8_000) } else { self.bytes(30.0, 16_000) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pretended line: so many bytes a millisecond, so long a way, and nothing ever lost.
    struct Wire {
        rate: Box<dyn Fn(f64) -> f64>,
        way: f64,
        free: f64,
    }

    /// Drives the line with as many full pictures as it lets through. Returns bytes a millisecond and how long pictures
    /// waited behind others (the worst and on average), all after `from`.
    fn drive(line: &mut Line, wire: &mut Wire, from: f64, until: f64) -> (f64, f64, f64) {
        let (mut now, mut total, mut bytes) = (0.0f64, 0u64, 0u64);
        let mut answers: VecDeque<(f64, Arrived)> = VecDeque::new();
        let mut pings: VecDeque<(f64, f64)> = VecDeque::from([(2.0 * wire.way, 0.0)]);
        let mut ping = 150.0;
        let (mut worst, mut waited, mut n) = (0.0f64, 0.0, 0.0);
        while now < until {
            if let Some((t, a)) = answers.front().copied() && t <= now {
                answers.pop_front();
                line.arrived(now, a);
                continue;
            }
            if let Some((t, at)) = pings.front().copied() && t <= now {
                pings.pop_front();
                line.trip_was(now, at);
                continue;
            }
            if ping <= now {
                pings.push_back((wire.free.max(now) + 2.0 * wire.way, now));
                ping += 150.0;
                continue;
            }
            if line.free_at() <= now {
                let size = line.room();
                let out = now + 6.0;
                line.sent(out, size);
                let wait = (wire.free - out).max(0.0);
                let (mut first, mut last) = (0.0, 0.0);
                let mut left = size;
                while left > 0 {
                    let p = left.min(PIECE);
                    wire.free = wire.free.max(out) + p as f64 / (wire.rate)(wire.free.max(out));
                    last = (wire.free + wire.way).floor();       // a browser's clock has steps of a millisecond
                    if left == size {
                        first = last;
                    }
                    left -= p;
                }
                total += size as u64;
                answers.push_back((wire.free + 2.0 * wire.way, Arrived { total, rest: (size - size.min(PIECE)) as u32, took: (last - first) as f32 }));
                if now >= from {
                    bytes += size as u64;
                    worst = worst.max(wait);
                    waited += wait;
                    n += 1.0;
                }
                now = out;
                continue;
            }
            let next = answers.front().map_or(f64::INFINITY, |a| a.0).min(line.free_at()).min(ping).min(pings.front().map_or(f64::INFINITY, |p| p.0));
            now = next.max(now + 0.1);
        }
        (bytes as f64 / (until - from), worst, waited / n)
    }

    #[test]
    fn it_finds_what_a_line_carries_and_never_lets_pictures_queue() {
        for mbit in [2.0, 8.0, 15.0, 50.0, 200.0, 800.0] {
            for way in [2.0, 20.0, 40.0, 90.0] {
                let rate = mbit * 125.0;
                let mut line = Line::new(None);
                let (got, worst, mean) = drive(&mut line, &mut Wire { rate: Box::new(move |_| rate), way, free: 0.0 }, 2500.0, 8000.0);
                println!("{mbit} Mbit/s, {way} ms: {:.0} %, waited {mean:.1} ms, at most {worst:.1}", 100.0 * got / rate);
                // a very fast line need not be filled: the encoder can't make pictures that quickly
                assert!(got > 0.72 * rate.min(25_000.0), "{mbit} Mbit/s, {way} ms: only {got} of {rate}");
                assert!(mean < 30.0 && worst < 90.0, "{mbit} Mbit/s, {way} ms: waited {mean} ms, at most {worst}");
            }
        }
    }

    #[test]
    fn a_line_that_gets_slow_and_quick_again() {
        let mut line = Line::new(Some(6000.0));
        let rate = |t: f64| if t < 3000.0 { 6250.0 } else if t < 6000.0 { 900.0 } else { 6250.0 };
        let mut wire = Wire { rate: Box::new(rate), way: 35.0, free: 0.0 };
        let mut l2 = Line::new(Some(6000.0));
        let (_, _, slow) = drive(&mut line, &mut wire, 4000.0, 6000.0);
        assert!(slow < 60.0, "waited {slow}");
        let (got, _, _) = drive(&mut l2, &mut Wire { rate: Box::new(rate), way: 35.0, free: 0.0 }, 7500.0, 10_000.0);
        assert!(got > 4000.0, "{got}");
    }

    #[test]
    fn nothing_odd_from_the_browser_hurts() {
        let mut l = Line::new(Some(f32::NAN));
        l.arrived(10.0, Arrived { total: 5, rest: 0, took: 0.0 });      // more than we ever sent
        assert_eq!(l.in_flight(), 0);
        l.sent(20.0, 1000);
        l.arrived(30.0, Arrived { total: 1000, rest: u32::MAX, took: -5.0 });
        assert_eq!(l.in_flight(), 0);
        assert!(l.rate() > 0.0 && l.rate() <= 125_000.0 && l.free_at().is_finite());
        l.trip_was(5.0, 10.0);
        assert!(l.trip() > 0.0);
    }

    #[test]
    fn a_silent_browser_gets_no_more() {
        let mut l = Line::new(None);
        let mut n = 0;
        while l.free_at().is_finite() && n < 1000 {
            l.sent(n as f64 * 100.0, 50_000);
            n += 1;
        }
        assert!(n < 20, "{n}");
    }
}
