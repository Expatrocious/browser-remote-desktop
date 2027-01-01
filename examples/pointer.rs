//! Tells what the pointer does on a monitor: `pointer MONITOR SECONDS [DIR]`, with its pictures written into DIR.
use remote_desktop::screen::pointer::{News, Pointer};
use remote_desktop::session::now;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let dir = a.get(3).cloned();
    let n = std::sync::atomic::AtomicU32::new(0);
    let p = Pointer::start(move |news| match news {
        News::At(at) => println!("{:8.1} at {at:?}", now()),
        News::Shape(s) => {
            let i = n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            println!("{:8.1} shape {i}: {:08x} {}x{} hot {:?} of {}", now(), s.id, s.w, s.h, s.hot, s.nominal);
            if let Some(d) = &dir && s.w > 0 {
                let _ = std::fs::write(format!("{d}/pointer-{i}.png"), s.png());
            }
        }
    })?;
    now();
    p.watch(Some(a[1].clone()));
    std::thread::sleep(std::time::Duration::from_secs_f64(a[2].parse()?));
    Ok(())
}
