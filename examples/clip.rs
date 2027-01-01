//! Tries the clipboard both ways, with wl-copy and wl-paste as the other side. Only for the lab desktop: it changes what
//! lies on the clipboard.
use remote_desktop::clip::Clip;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn copy(args: &[&str], what: &[u8]) {
    use std::io::Write as _;
    let mut c = Command::new("wl-copy").args(args).stdin(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(what).unwrap();
    c.wait().unwrap();
}

fn paste(args: &[&str]) -> Vec<u8> {
    Command::new("wl-paste").args(args).output().unwrap().stdout
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    assert!(std::env::var_os("RD_OWN_SESSION").is_some(), "only in the lab");
    let news = Arc::new(Mutex::new(Vec::new()));
    copy(&[], b"was there before");
    let n = news.clone();
    let c = Clip::start(move |k| n.lock().unwrap().push(k))?;
    c.watch(true);
    let pause = || tokio::time::sleep(Duration::from_millis(150));
    pause().await;
    copy(&[], "from the desktop: grüße ♥".as_bytes());
    pause().await;
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7919 >> 5) as u8).collect();
    copy(&["--type", "image/png"], &big);
    pause().await;
    assert_eq!(c.read(true).await.map(|r| (r.0, r.1 == big)), Some(("image/png".into(), true)));
    let before = news.lock().unwrap().len();
    let t = std::time::Instant::now();
    c.put_text("from the phone: привет 1½").await?;
    println!("put after {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    assert_eq!(String::from_utf8_lossy(&paste(&["-n"])), "from the phone: привет 1½");
    c.put_picture("image/png", big.clone()).await?;
    assert!(paste(&["--type", "image/png"]) == big);
    let long = "x".repeat(1_000_000);
    c.put_text(&long).await?;
    assert!(paste(&["-n"]) == long.as_bytes());
    assert_eq!(c.read(false).await.map(|r| r.1.len()), Some(1_000_000));
    assert_eq!(news.lock().unwrap().len(), before, "our own things are no news");
    // it stays when nobody looks any more, and something new from the desktop takes its place
    c.watch(false);
    pause().await;
    assert!(paste(&["-n"]) == long.as_bytes());
    copy(&["--sensitive"], b"a password");
    c.watch(true);
    pause().await;
    copy(&["--sensitive"], b"another password");
    pause().await;
    for k in news.lock().unwrap().iter() {
        println!("{k:?}");
    }
    Ok(())
}
