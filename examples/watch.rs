//! Joins the desktop like a browser on a pretended line: watch SECONDS MBIT TRIP
use remote_desktop::screen::{codec::Codec, desk::*};
use remote_desktop::serve::line::*;
use remote_desktop::session::now;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    unsafe { std::env::set_var("AMD_DEBUG", "lowlatencyenc") };
    let a: Vec<f64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let (secs, mbit, trip) = (a[0], a[1], a[2]);
    let desk = Desk::start(None, |s| println!("{:?} {:?}", s.watching, s.monitors))?;
    let line = Arc::new(Mutex::new(Line::new(None)));
    line.lock().unwrap().trip_was(now(), now() - trip);
    let (tx, rx) = mpsc::channel();
    let begun = now();
    desk.ask(Ask::Join { id: 1, codec: Codec::H264, line: line.clone(), mark: Default::default(), out: Box::new(move |e| { let _ = tx.send((now(), e)); }) });
    let (mut free, mut total) = (0.0f64, 0u64);
    let mut film = Vec::new();
    let mut answers = std::collections::VecDeque::new();
    while now() - begun < secs * 1e3 {
        while let Some((t, a)) = answers.front().copied() && t <= now() {
            answers.pop_front();
            line.lock().unwrap().arrived(now(), a);
            desk.nudge();
        }
        let Ok((t, e)) = rx.recv_timeout(Duration::from_micros(500)) else { continue };
        match e {
            Event::Screen { monitor, codec } => println!("{:8.1} {codec:?} {monitor:?}", t - begun),
            Event::Trouble(w) => println!("{:8.1} trouble: {w}", t - begun),
            Event::Picture(p, _) => {
                let n = p.data.len();
                let begin = free.max(t);
                free = begin + n as f64 / (mbit * 125.0);
                total += n as u64;
                let first = n.min(PIECE);
                answers.push_back((free + trip, Arrived { total, rest: (n - first) as u32, took: ((n - first) as f64 / (mbit * 125.0)) as f32 }));
                println!("{:8.1} {}{} q {:2} {:7} bytes, look {:4.1} make {:4.1}, waits {:4.1}, there {:8.1}, rate {:.0} Mbit/s", t - begun, if p.key { "K" } else { " " }, if p.step { "step" } else { "    " }, p.q, n, p.looked, p.made,
                    begin - t, free + trip / 2.0 - begun, line.lock().unwrap().rate() / 125.0);
                film.extend(p.data);
            }
        }
    }
    desk.ask(Ask::Leave(1));
    if let Some(f) = std::env::var_os("FILM") {
        std::fs::write(f, film)?;
    }
    Ok(())
}
