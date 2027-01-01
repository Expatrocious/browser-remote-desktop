//! Listens to what the computer plays for some seconds and tells what came: `sound SECONDS`.
use remote_desktop::{session::now, sound::Sound};
use std::sync::{Arc, Mutex};

fn main() -> anyhow::Result<()> {
    let seconds: f64 = std::env::args().nth(1).as_deref().unwrap_or("3").parse()?;
    let got: Arc<Mutex<Vec<(f64, usize, f64)>>> = Arc::default();
    let g = got.clone();
    let s = Sound::start(move |p| {
        let loud = (p.pcm.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / p.pcm.len().max(1) as f64).sqrt();
        g.lock().unwrap().push((now(), p.opus.len(), loud));
    }, |why| println!("trouble: {why}"))?;
    now();
    s.listen(true);
    std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    s.listen(false);
    let g = got.lock().unwrap();
    let gaps: Vec<f64> = g.windows(2).map(|w| w[1].0 - w[0].0).collect();
    println!("{} packets, first after {:.0} ms, {} bytes, longest gap {:.1} ms", g.len(), g.first().map_or(0.0, |p| p.0), g.iter().map(|p| p.1).sum::<usize>(),
        gaps.iter().copied().fold(0.0, f64::max));
    let mut at = 0.0;
    for p in g.iter() {
        if p.0 - at > 250.0 || p.1 == 0 {
            println!("{:7.0} ms: {:4} bytes, loudness {:.0}", p.0, p.1, p.2);
            at = p.0;
        }
    }
    Ok(())
}
