//! The page itself: HTML, styles and scripts lie in this program. They go out as one answer, so a phone far away has
//! everything after one trip.

use super::http::{Answer, answer, head, set, text};
use super::{login, theme::Theme};
use crate::util::{base64, hex, lock, sha256};
use hyper::StatusCode;
use hyper::header::{self, HeaderMap};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

macro_rules! files {
    ($($name:literal),* $(,)?) => { &[$(($name, include_bytes!(concat!("../../page/", $name)) as &[u8])),*] };
}

const FILES: &[(&str, &[u8])] = files![
    "index.html", "login.html", "style.css", "sw.js", "worklet.js",
    "util.js", "settings.js", "icons.js", "link.js", "decode.js", "screen.js", "send.js", "pointer.js", "keys.js", "touch.js", "mouse.js",
    "bars.js", "sound.js", "clip.js", "files.js", "face.js", "windows.js", "menu.js", "main.js",
    "icons/icon-180.png", "icons/icon-192.png", "icons/icon-512.png",
];
/// The scripts of the page, each after those it needs. They become one.
const SCRIPTS: [&str; 19] = [
    "util.js", "settings.js", "icons.js", "link.js", "decode.js", "screen.js", "send.js", "pointer.js", "keys.js", "touch.js", "mouse.js",
    "bars.js", "sound.js", "clip.js", "files.js", "face.js", "windows.js", "menu.js", "main.js",
];

/// For the page that asks for the password.
pub const RULES: &str = "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; \
    worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

const HEAD: &str = "<link rel=\"manifest\" href=\"/manifest.webmanifest\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\">\
    <link rel=\"icon\" href=\"/icon-192.png\"><meta name=\"apple-mobile-web-app-capable\" content=\"yes\"><meta name=\"mobile-web-app-capable\" content=\"yes\">\
    <meta name=\"apple-mobile-web-app-title\" content=\"Desktop\"><meta name=\"apple-mobile-web-app-status-bar-style\" content=\"black-translucent\">";

struct Built {
    theme: Theme,
    version: String,
    script: String,
    plain: Vec<u8>,
    packed: Vec<u8>,
}

pub struct Page {
    /// where the files are read from instead, every time anew: for working on them
    dir: Option<PathBuf>,
    built: Mutex<Option<Arc<Built>>>,
}

fn packed(data: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = std::io::Write::write_all(&mut z, data);
    z.finish().unwrap_or_default()
}

/// Several modules as one: without the lines in which they ask for each other.
fn bundle(parts: impl Iterator<Item = String>) -> String {
    let mut all = String::from("'use strict';\n");
    for p in parts {
        for l in p.lines().filter(|l| !l.starts_with("import ")) {
            all += l.strip_prefix("export ").unwrap_or(l);
            all.push('\n');
        }
    }
    all
}

impl Page {
    pub fn new(dir: Option<PathBuf>) -> Page {
        Page { dir, built: Mutex::new(None) }
    }

    fn file(&self, name: &str) -> Option<Cow<'static, [u8]>> {
        let kept = FILES.iter().find(|f| f.0 == name)?;
        match &self.dir {
            Some(d) => std::fs::read(d.join(name)).ok().map(Cow::Owned),
            None => Some(Cow::Borrowed(kept.1)),
        }
    }

    fn words(&self, name: &str) -> String {
        self.file(name).map(|f| String::from_utf8_lossy(&f).into_owned()).unwrap_or_default()
    }

    fn build(&self) -> Arc<Built> {
        let theme = Theme::now();
        let mut built = lock(&self.built);
        if self.dir.is_none() && let Some(b) = built.as_ref().filter(|b| b.theme == theme) {
            return b.clone();
        }
        let (html, style) = (self.words("index.html"), self.words("style.css"));
        let script = bundle(SCRIPTS.iter().map(|s| self.words(s)));
        // the version is that of the program's own parts: another colour is not another page
        let version = hex(&sha256([html.as_bytes(), style.as_bytes(), script.as_bytes()].concat().as_slice())[..6]);
        let script = format!("const PAGE = '{version}';\n{script}");
        let head = format!("{HEAD}<meta name=\"theme-color\" content=\"{}\"><style id=\"theme\">{}</style>", theme.panel, theme.css());
        let page = html.replace("<!--head-->", &head).replace("<!--style-->", &format!("<style>{style}</style>"))
            .replace("<!--script-->", &format!("<script type=\"module\">{script}</script>"));
        let b = Arc::new(Built { theme, version, packed: packed(page.as_bytes()), plain: page.into_bytes(), script: base64(&sha256(script.as_bytes())) });
        *built = Some(b.clone());
        b
    }

    pub fn version(&self) -> String {
        self.build().version.clone()
    }

    pub fn whole(&self, h: &HeaderMap) -> Answer {
        let b = self.build();
        let tag = format!("\"{}-{}\"", b.version, &hex(&sha256(b.theme.css().as_bytes()))[..8]);
        let mut a = if head(h, "if-none-match").contains(&tag) {
            answer(StatusCode::NOT_MODIFIED, "text/html; charset=utf-8", "")
        } else if head(h, "accept-encoding").contains("gzip") {
            let mut a = answer(StatusCode::OK, "text/html; charset=utf-8", b.packed.clone());
            set(&mut a, header::CONTENT_ENCODING, "gzip");
            a
        } else {
            answer(StatusCode::OK, "text/html; charset=utf-8", b.plain.clone())
        };
        // nothing runs here but the one script above, and it talks to nobody but us
        let forwarded = head(h, "x-forwarded-host");
        let host = if forwarded.is_empty() { head(h, "host") } else { forwarded };
        let host: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c)).collect();
        let name = host.rsplit_once(':').map_or(&*host, |(n, _)| n);
        set(&mut a, header::CONTENT_SECURITY_POLICY, &format!(
            "default-src 'none'; script-src 'self' 'sha256-{}' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; \
             connect-src 'self' ws://{host} wss://{host} https://{name}:*; worker-src 'self' blob:; manifest-src 'self'; form-action 'self'; \
             frame-ancestors 'none'; base-uri 'none'", b.script));
        set(&mut a, header::ETAG, &tag);
        set(&mut a, header::CACHE_CONTROL, "no-cache");
        set(&mut a, header::VARY, "Accept-Encoding");
        a
    }

    pub fn login(&self, message: &str, keys: bool) -> String {
        let t = Theme::now();
        let head = format!("{HEAD}<meta name=\"theme-color\" content=\"{}\"><style>{}</style>", t.panel, t.css());
        login::page(&self.words("login.html"), &head, message, keys)
    }

    /// Everything else that belongs to it.
    pub fn part(&self, name: &str, _query: &str, _h: &HeaderMap) -> Answer {
        let (file, kind, keep) = match name {
            "manifest.webmanifest" => {
                let t = Theme::now();
                let icon = |n: u32, more: &str| format!("{{\"src\":\"/icon-{n}.png\",\"sizes\":\"{n}x{n}\",\"type\":\"image/png\"{more}}}");
                return answer(StatusCode::OK, "application/manifest+json", format!(
                    "{{\"name\":\"Remote Desktop\",\"short_name\":\"Desktop\",\"start_url\":\"/\",\"scope\":\"/\",\"display\":\"fullscreen\",\
                     \"display_override\":[\"fullscreen\",\"standalone\"],\"orientation\":\"any\",\"background_color\":\"{}\",\"theme_color\":\"{}\",\"icons\":[{},{},{}]}}",
                    t.page, t.panel, icon(192, ""), icon(512, ""), icon(512, ",\"purpose\":\"maskable\"")));
            }
            "apple-touch-icon.png" => ("icons/icon-180.png", "image/png", true),
            "icon-192.png" => ("icons/icon-192.png", "image/png", true),
            "icon-512.png" => ("icons/icon-512.png", "image/png", true),
            "sw.js" => ("sw.js", "text/javascript; charset=utf-8", false),
            "worklet.js" => ("worklet.js", "text/javascript; charset=utf-8", false),
            _ => return text(StatusCode::NOT_FOUND, "there is nothing here"),
        };
        let mut a = answer(StatusCode::OK, kind, self.file(file).unwrap_or_default().into_owned());
        if keep {
            set(&mut a, header::CACHE_CONTROL, "public, max-age=86400");
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_become_one() {
        let all = bundle(["import { a } from './a.js';\nexport const b = a;\n".to_owned(), "export function c() {\n  return b;\n}\n".into()].into_iter());
        assert_eq!(all, "'use strict';\nconst b = a;\nfunction c() {\n  return b;\n}\n");
    }

    #[test]
    fn nothing_is_left_open_in_the_page() {
        let p = Page::new(None);
        let b = p.build();
        let html = String::from_utf8(b.plain.clone()).unwrap();
        for hole in ["<!--head-->", "<!--style-->", "<!--script-->"] {
            assert!(!html.contains(hole), "{hole}");
        }
        assert!(!html.contains("\nimport ") && !html.contains("\nexport "));
        assert!(!p.login("a <b>", false).contains("a <b>"));
    }
}
