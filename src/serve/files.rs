//! Files: looking around in the home folder (nothing hidden), taking from it, putting into it.

use super::House;
use super::http::{Answer, disposition, head, json, set, text};
use bytes::{Bytes, BytesMut};
use http_body_util::BodyExt as _;
use hyper::body::{Frame, Incoming};
use hyper::header::{self, HeaderMap};
use hyper::{Response, StatusCode};
use serde_json::{Value, json as value};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::UNIX_EPOCH;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};

/// So much may come in with one file.
const MOST: u64 = 4 << 30;
const LISTED: usize = 500;

type No = (StatusCode, &'static str);

/// A place in the home folder. Nothing hidden, nothing above it, and no link that leads out of it.
fn place(home: &Path, rel: &str, must_be: bool) -> Result<PathBuf, No> {
    let mut at = home.to_path_buf();
    for p in rel.trim().split('/').filter(|p| !p.is_empty() && *p != ".") {
        if p.starts_with('.') || p.contains('\0') {
            return Err((StatusCode::FORBIDDEN, "hidden or parent paths are not allowed"));
        }
        at.push(p);
    }
    // what is there already must really lie in the home folder; what is not there yet, its nearest folder
    let mut real = at.as_path();
    let found = loop {
        match real.canonicalize() {
            Ok(r) => break r,
            Err(_) if must_be => return Err((StatusCode::NOT_FOUND, "there is no such file")),
            Err(_) => real = real.parent().ok_or((StatusCode::NOT_FOUND, "there is no such file"))?,
        }
    };
    if !found.starts_with(home) {
        return Err((StatusCode::FORBIDDEN, "outside the home folder"));
    }
    Ok(if real == at { found } else { at })
}

fn rel(home: &Path, p: &Path) -> String {
    p.strip_prefix(home).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default()
}

fn no((status, why): No) -> Answer {
    text(status, why)
}

fn look(home: &Path, dir: &str) -> Result<Value, No> {
    let d = place(home, dir, true)?;
    if !d.is_dir() {
        return Err((StatusCode::BAD_REQUEST, "not a folder"));
    }
    let mut all: Vec<(bool, u64, u64, String)> = Vec::new();
    for e in std::fs::read_dir(&d).map_err(|_| (StatusCode::FORBIDDEN, "no access"))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // (canonicalize follows links: what leads out of the home folder is not shown)
        if name.starts_with('.') || !e.path().canonicalize().is_ok_and(|r| r.starts_with(home)) {
            continue;
        }
        let Ok(m) = std::fs::metadata(e.path()) else { continue };
        let time = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs());
        all.push((m.is_dir(), time, m.len(), name));
    }
    // folders first by name, then files, the newest first
    all.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| if a.0 { std::cmp::Ordering::Equal } else { b.1.cmp(&a.1) }).then_with(|| a.3.to_lowercase().cmp(&b.3.to_lowercase()))
    });
    let more = all.len() > LISTED;
    let entries: Vec<Value> = all.into_iter().take(LISTED)
        .map(|(dir, mtime, size, name)| value!({ "name": name, "dir": dir, "size": if dir { Value::Null } else { size.into() }, "mtime": mtime })).collect();
    let parent = if d == home { Value::Null } else { rel(home, d.parent().unwrap_or(home)).into() };
    Ok(value!({ "dir": rel(home, &d), "parent": parent, "entries": entries, "truncated": more }))
}

pub async fn list(house: &House, dir: &str) -> Answer {
    let (home, dir) = (house.home.clone(), dir.to_owned());
    match tokio::task::spawn_blocking(move || look(&home, &dir)).await {
        Ok(Ok(v)) => json(StatusCode::OK, &v),
        Ok(Err(e)) => no(e),
        Err(_) => text(StatusCode::INTERNAL_SERVER_ERROR, ""),
    }
}

/// What a browser needs to know to show a file itself.
fn kind(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("heic") => "image/heic",
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("wav") => "audio/wav",
        Some("ogg" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("pdf") => "application/pdf",
        Some("zip") => "application/zip",
        // text is shown as text whatever it is: a page out of the home folder must not run as one of ours
        Some("txt" | "md" | "log" | "json" | "csv" | "html" | "htm" | "js" | "css" | "py" | "rs" | "sh" | "toml" | "yaml" | "yml" | "xml" | "svg") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `bytes=a-b` of a file of this length: where to begin and how much.
fn range(asked: &str, len: u64) -> Option<Result<(u64, u64), ()>> {
    let one = asked.strip_prefix("bytes=")?;
    if one.contains(',') {
        return None;
    }
    let (a, b) = one.split_once('-')?;
    let (from, to) = if a.is_empty() {
        let last: u64 = b.parse().ok()?;
        (len.saturating_sub(last), len.checked_sub(1).unwrap_or(0))
    } else {
        (a.parse().ok()?, if b.is_empty() { len.saturating_sub(1) } else { b.parse::<u64>().ok()?.min(len.saturating_sub(1)) })
    };
    Some(if from >= len || to < from { Err(()) } else { Ok((from, to - from + 1)) })
}

pub async fn download(house: &House, path: &str, inline: bool, h: &HeaderMap) -> Answer {
    let file = match place(&house.home, path, true) {
        Ok(f) => f,
        Err(e) => return no(e),
    };
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(mut f) = tokio::fs::File::open(&file).await else { return text(StatusCode::FORBIDDEN, "no access") };
    let Ok(about) = f.metadata().await else { return text(StatusCode::FORBIDDEN, "no access") };
    if !about.is_file() {
        return text(StatusCode::BAD_REQUEST, "not a file");
    }
    let len = about.len();
    let (status, from, count) = match range(head(h, "range"), len) {
        None => (StatusCode::OK, 0, len),
        Some(Ok((a, n))) => (StatusCode::PARTIAL_CONTENT, a, n),
        Some(Err(())) => {
            let mut a = text(StatusCode::RANGE_NOT_SATISFIABLE, "");
            set(&mut a, header::CONTENT_RANGE, &format!("bytes */{len}"));
            return a;
        }
    };
    if from > 0 && f.seek(SeekFrom::Start(from)).await.is_err() {
        return text(StatusCode::INTERNAL_SERVER_ERROR, "");
    }
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
    tokio::spawn(async move {
        let mut left = count;
        while left > 0 {
            let mut buf = BytesMut::with_capacity(left.min(128 * 1024) as usize);
            let got = (&mut f).take(left).read_buf(&mut buf).await;
            let part = match got {
                Ok(0) => Err(std::io::ErrorKind::UnexpectedEof.into()),       // it became shorter: better no file than half of one
                Ok(n) => {
                    left -= n as u64;
                    Ok(buf.freeze())
                }
                Err(e) => Err(e),
            };
            let end = part.is_err();
            if tx.send(part).await.is_err() || end {
                return;
            }
        }
    });
    let mut a = Response::new(Parts(rx).boxed_unsync());
    *a.status_mut() = status;
    set(&mut a, header::CONTENT_TYPE, kind(&name));
    set(&mut a, header::CONTENT_LENGTH, &count.to_string());
    set(&mut a, header::ACCEPT_RANGES, "bytes");
    set(&mut a, header::CONTENT_DISPOSITION, &disposition(&name, inline));
    set(&mut a, header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'");
    if status == StatusCode::PARTIAL_CONTENT {
        set(&mut a, header::CONTENT_RANGE, &format!("bytes {from}-{}/{len}", from + count - 1));
    }
    a
}

/// The parts of a file as they are read.
struct Parts(tokio::sync::mpsc::Receiver<std::io::Result<Bytes>>);

impl hyper::body::Body for Parts {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<std::io::Result<Frame<Bytes>>>> {
        self.0.poll_recv(cx).map(|p| p.map(|r| r.map(Frame::data)))
    }
}

/// A name a file may have here: no folders, nothing hidden, no signs other systems can't bear, and short enough (a file
/// system allows 255 bytes, and a Cyrillic letter is two).
fn clean(name: &str) -> String {
    let name = name.replace('\\', "/");
    let name: String = name.rsplit('/').next().unwrap_or("").chars().filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c)).collect();
    let name = name.trim().trim_start_matches('.').trim();
    if name.is_empty() {
        return "upload".into();
    }
    let (stem, end) = split(name);
    let mut room = 200 - end.len();
    while !stem.is_char_boundary(room.min(stem.len())) {
        room -= 1;
    }
    format!("{}{end}", stem[..room.min(stem.len())].trim_end())
}

/// The name and its ending (with the dot), if it has one.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 20 => name.split_at(i),
        _ => (name, ""),
    }
}

/// The same name with a number if there is one like it already.
fn free(dir: &Path, name: &str) -> PathBuf {
    let (stem, end) = split(name);
    std::iter::once(dir.join(name)).chain((1..).map(|i| dir.join(format!("{stem} ({i}){end}")))).find(|p| std::fs::symlink_metadata(p).is_err()).expect("endless")
}

pub async fn upload(house: &House, dir: &str, name: &str, mut body: Incoming) -> Answer {
    let dir = match place(&house.home, dir, false) {
        Ok(d) => d,
        Err(e) => return no(e),
    };
    if std::fs::create_dir_all(&dir).is_err() || !dir.is_dir() {
        return text(StatusCode::BAD_REQUEST, "not a folder");
    }
    let name = clean(name);
    let part = free(&dir, &format!(".{name}.part"));
    let done = async {
        let mut f = tokio::io::BufWriter::with_capacity(1 << 20, tokio::fs::OpenOptions::new().write(true).create_new(true).open(&part).await?);
        let mut total = 0u64;
        while let Some(frame) = body.frame().await {
            let Ok(data) = frame.map_err(std::io::Error::other)?.into_data() else { continue };
            total += data.len() as u64;
            if total > MOST {
                return Err(std::io::ErrorKind::FileTooLarge.into());
            }
            f.write_all(&data).await?;
        }
        f.flush().await?;
        let to = free(&dir, &name);
        std::fs::rename(&part, &to)?;
        Ok::<_, std::io::Error>(to.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }.await;
    match done {
        Ok(saved) => {
            let at = rel(&house.home, &dir);
            house.notify("File received", &format!("{saved} in {}", if at.is_empty() { "Home" } else { &at }));
            json(StatusCode::OK, &value!({ "saved": saved, "dir": at }))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            match e.kind() {
                std::io::ErrorKind::FileTooLarge => text(StatusCode::PAYLOAD_TOO_LARGE, "more than 4 GB"),
                std::io::ErrorKind::StorageFull => text(StatusCode::INSUFFICIENT_STORAGE, "the disk is full"),
                _ => text(StatusCode::INTERNAL_SERVER_ERROR, "the file could not be saved"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (a, b) in [
            ("photo.jpg", "photo.jpg"), ("../../etc/passwd", "passwd"), ("C:\\x\\y.txt", "y.txt"), ("...", "upload"), ("", "upload"),
            (".hidden", "hidden"), ("a:b?.txt", "ab.txt"), ("  two words .txt", "two words.txt"),
        ] {
            assert_eq!(clean(a), b, "{a}");
        }
        let long = clean(&format!("{}.jpeg", "я".repeat(300)));
        assert!(long.len() <= 205 && long.ends_with("я.jpeg"), "{long}");
    }

    #[test]
    fn parts_of_a_file() {
        assert_eq!(range("", 10), None);
        assert_eq!(range("bytes=0-", 10), Some(Ok((0, 10))));
        assert_eq!(range("bytes=2-4", 10), Some(Ok((2, 3))));
        assert_eq!(range("bytes=2-400", 10), Some(Ok((2, 8))));
        assert_eq!(range("bytes=-3", 10), Some(Ok((7, 3))));
        assert_eq!(range("bytes=10-", 10), Some(Err(())));
        assert_eq!(range("bytes=5-2", 10), Some(Err(())));
        assert_eq!(range("bytes=0-1,4-5", 10), None);
        assert_eq!(range("bytes=0-", 0), Some(Err(())));
    }

    #[test]
    fn nobody_gets_out_of_the_home_folder() {
        let home = std::env::temp_dir().canonicalize().unwrap().join(format!("rd-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("Downloads/new")).unwrap();
        std::fs::create_dir_all(home.join(".secret")).unwrap();
        std::fs::write(home.join("Downloads/a.txt"), "a").unwrap();
        std::os::unix::fs::symlink("/etc", home.join("out")).unwrap();
        std::os::unix::fs::symlink(home.join("Downloads"), home.join("in")).unwrap();
        assert_eq!(place(&home, "", true).unwrap(), home);
        assert_eq!(place(&home, "/Downloads//./a.txt", true).unwrap(), home.join("Downloads/a.txt"));
        assert_eq!(place(&home, "in/a.txt", true).unwrap(), home.join("Downloads/a.txt"));
        for bad in ["..", "Downloads/../..", ".secret", "Downloads/.x", "out", "out/passwd", "out/new", "nothing"] {
            assert!(place(&home, bad, true).is_err(), "{bad}");
        }
        assert!(place(&home, "out/new", false).is_err());
        assert_eq!(place(&home, "Downloads/x/y", false).unwrap(), home.join("Downloads/x/y"));
        let l = look(&home, "").unwrap();
        let names: Vec<&str> = l["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Downloads", "in"]);
        assert_eq!(look(&home, "Downloads").unwrap()["parent"], "");
        assert_eq!(l["parent"], Value::Null);
        assert_eq!(free(&home.join("Downloads"), "a.txt"), home.join("Downloads/a (1).txt"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
