//! What a page that is being scrolled costs, straight and led in small steps.
//! scroll A.bgra B.bgra : two 3840 x 2160 pictures, laid one under the other as a long page.
use remote_desktop::screen::{codec::Codec, gpu::*, motion::*, va::*};
use std::os::fd::{AsFd, AsRawFd};
use std::time::Instant;

const W: usize = 3840;
const H: usize = 2160;
const BAR: usize = 70;

fn main() -> anyhow::Result<()> {
    unsafe { std::env::set_var("AMD_DEBUG", "lowlatencyenc") };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut page = std::fs::read(&args[0])?;
    page.extend(std::fs::read(&args[1])?);
    let gpu = Gpu::open(None)?;
    let va = Va::open(gpu.node.as_fd())?;
    let buf = gpu.buffer(W as u32, H as u32, fourcc(b"XR24"), &[0])?;
    let (pitch, len) = (buf.planes[0].pitch as usize, buf.planes[0].pitch as usize * H);
    let at = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, buf.planes[0].fd.as_raw_fd(), buf.planes[0].offset as i64) };
    assert!(at != libc::MAP_FAILED);
    let mem = unsafe { std::slice::from_raw_parts_mut(at.cast::<u8>(), len) };
    let tex = gpu.texture(&buf)?;
    let mut show = |offset: usize| {
        for y in 0..H {
            let from = if y < BAR { y } else { y + offset };
            mem[y * pitch..][..W * 4].copy_from_slice(&page[from * W * 4..][..W * 4]);
        }
    };
    let size = (W as u32, H as u32);
    let reach: i32 = std::env::var("REACH").ok().and_then(|r| r.parse().ok()).unwrap_or(32);
    for step in [-250i32, 20, 64, 97, 120, 200, 300] {
        for qp in [22u8, 30] {
            let mut enc = Encoder::new(&va, Codec::H264, size)?;
            let (y, c) = enc.input()?;
            let (y, c) = (gpu.texture(&y)?, gpu.texture(&c)?);
            let scan = Scanner::new(&gpu, size, false)?;
            let start = if step < 0 { 1000 } else { 0 };
            show(start);
            scan.scan(&tex, &y, &c)?;
            let mut out = enc.encode(false, qp, &[])?.data;
            out.extend(enc.encode(false, qp, &[])?.data);
            show((start as i32 + step) as usize);
            let t0 = Instant::now();
            let found = scan.scan(&tex, &y, &c)?.to_vec();
            let t1 = Instant::now();
            let mut weight = vec![0; scan.across as usize];
            for (i, f) in found.iter().enumerate().filter(|(_, f)| f.changed()) {
                weight[i % scan.across as usize] += f.detail();
            }
            let cols = witnesses(&weight, 12);
            let strips = scan.strips(&y, &c, &cols)?;
            let t2 = Instant::now();
            let d = distance(&strips.iter().map(|(o, n)| Strip { old: o, new: n }).collect::<Vec<_>>());
            let t3 = Instant::now();
            let Some(d) = d else { println!("step {step}: nothing found ({} columns)", cols.len()); continue };
            let (m, a, b) = scan.misses(&y, &c, (0, d))?;
            let t4 = Instant::now();
            let area = area(m, |x, y| found[y * scan.across as usize + x].changed(), a, b, d);
            let t5 = Instant::now();
            let Some(area) = area else { println!("step {step}: moved {d}, but where?"); continue };
            let n = (d.abs() + reach - 1) / reach;
            let (mut bytes, mut relay, mut coding) = (Vec::new(), 0.0, 0.0);
            for k in 1..=n {
                let t = Instant::now();
                if k < n {
                    scan.relay(&tex, &y, &c, area, d * k / n & !1, d)?;
                } else {
                    scan.scan(&tex, &y, &c)?;
                }
                relay += t.elapsed().as_secs_f64() * 1e3;
                let t = Instant::now();
                let p = enc.encode(false, qp, &[])?;
                coding += t.elapsed().as_secs_f64() * 1e3;
                bytes.push(p.data.len());
                out.extend(p.data);
            }
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e3;
            println!("step {step:4} qp {qp}: moved {d:4} {area:?}  look {:.2} rows {:.2} vote {:.2} fit {:.2} area {:.2}  {n} steps: {relay:.1} + {coding:.1} ms, {:.1} KB {bytes:?}",
                ms(t0, t1), ms(t1, t2), ms(t2, t3), ms(t3, t4), ms(t4, t5), bytes.iter().sum::<usize>() as f64 / 1e3);
            if let Some(dir) = args.get(2) {
                std::fs::write(format!("{dir}/step{step}_{qp}.h264"), out)?;
                let mut raw = Vec::with_capacity(W * H * 4);
                for y in 0..H {
                    let from = if y < BAR { y } else { (y as i32 + start as i32 + step) as usize };
                    raw.extend_from_slice(&page[from * W * 4..][..W * 4]);
                }
                std::fs::write(format!("{dir}/step{step}.bgra"), raw)?;
            }
        }
    }
    Ok(())
}
