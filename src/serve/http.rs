//! What the browser can ask for over plain HTTP: the page and its parts, signing in, files. Everything that should be
//! quick goes over the conversation (talk.rs) instead.

use super::{House, files, login, login::No, page, talk, wish, ws};
use crate::util::field;
use bytes::Bytes;
use http_body_util::{BodyExt as _, Full, Limited, combinators::UnsyncBoxBody};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;

pub type Body = UnsyncBoxBody<Bytes, std::io::Error>;
pub type Answer = Response<Body>;

pub fn full(data: impl Into<Bytes>) -> Body {
    Full::new(data.into()).map_err(|e: Infallible| match e {}).boxed_unsync()
}

pub fn answer(status: StatusCode, kind: &str, data: impl Into<Bytes>) -> Answer {
    let mut a = Response::new(full(data));
    *a.status_mut() = status;
    set(&mut a, header::CONTENT_TYPE, kind);
    a
}

pub fn text(status: StatusCode, words: &str) -> Answer {
    answer(status, "text/plain; charset=utf-8", words.to_owned())
}

pub fn json(status: StatusCode, v: &serde_json::Value) -> Answer {
    answer(status, "application/json", v.to_string())
}

pub fn set(a: &mut Answer, name: HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        a.headers_mut().insert(name, v);
    }
}

fn go_to(place: &str) -> Answer {
    let mut a = text(StatusCode::FOUND, "");
    set(&mut a, header::LOCATION, place);
    a
}

pub fn head<'a>(h: &'a HeaderMap, name: &str) -> &'a str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// The name this page was opened under: a proxy in front of us passes it on.
fn host(h: &HeaderMap) -> &str {
    let f = head(h, "x-forwarded-host");
    if f.is_empty() { head(h, "host") } else { f }
}

/// Does this come from our own page? Browsers say so with everything that could change something.
pub fn own_page(h: &HeaderMap) -> bool {
    let o = head(h, "origin");
    !o.is_empty() && o.split_once("://").map_or(o, |(_, host)| host) == host(h)
}

fn is_https(h: &HeaderMap) -> bool {
    head(h, "x-forwarded-proto") == "https"
}

/// Serves one connection of a browser (or of the proxy in front of us).
pub async fn serve(house: Arc<House>, io: tokio::net::TcpStream) {
    let _ = io.set_nodelay(true);
    let service = hyper::service::service_fn(move |req| {
        let house = house.clone();
        async move { Ok::<_, Infallible>(finish(route(&house, req).await)) }
    });
    // a browser that goes away in the middle is nothing to tell anybody
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(std::time::Duration::from_secs(120))
        .max_buf_size(64 * 1024)
        .serve_connection(TokioIo::new(io), service)
        .with_upgrades()
        .await;
}

/// What every answer says about itself.
fn finish(mut a: Answer) -> Answer {
    let h = a.headers_mut();
    for (k, v) in [
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // (with "no-referrer" a browser would not even tell us that our own form comes from us)
        (header::REFERRER_POLICY, "same-origin"),
        (header::CACHE_CONTROL, "no-store"),
        // alone in its process: nobody else's page can look in, and the clock gets finer than a millisecond
        (HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
        (HeaderName::from_static("cross-origin-embedder-policy"), "require-corp"),
        (HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
    ] {
        h.entry(k).or_insert(HeaderValue::from_static(v));
    }
    a
}

async fn route(house: &Arc<House>, req: Request<Incoming>) -> Answer {
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    let get = req.method() == Method::GET;
    let post = req.method() == Method::POST;
    let session = house.door.session(head(req.headers(), "cookie"));
    // what anybody may see
    match &*path {
        "/login" if get => return if session.is_some() { go_to("/") } else { login_page(house, "", StatusCode::OK) },
        "/login" if post => return enter(house, req).await,
        "/manifest.webmanifest" | "/apple-touch-icon.png" | "/icon-192.png" | "/icon-512.png" | "/sw.js" if get => {
            return house.page.part(&path[1..], "", req.headers());
        }
        // (a device that recognizes its owner: see passkey.rs)
        "/key/ask" | "/key/enter" if post => {
            if head(req.headers(), "x-rd-request") != "1" || !own_page(req.headers()) {
                return text(StatusCode::FORBIDDEN, "bad request origin");
            }
            return if path == "/key/ask" { json(StatusCode::OK, &json!({ "question": house.door.question(session) })) } else { enter_by_key(house, req).await };
        }
        "/session" if get => return text(if session.is_some() { StatusCode::NO_CONTENT } else { StatusCode::UNAUTHORIZED }, ""),
        _ => {}
    }
    let Some(session) = session else {
        return if get && !path.starts_with("/api/") && path != "/talk" && path != "/ticket" {
            go_to("/login")
        } else {
            text(StatusCode::UNAUTHORIZED, "sign in first")
        };
    };
    match &*path {
        "/" if get => return house.page.whole(req.headers()),
        "/talk" if get => return upgrade(house, req, session),
        "/api/files" if get => return files::list(house, &field(&query, "dir").unwrap_or_else(|| "Downloads".into())).await,
        "/api/download" if get => {
            return files::download(house, &field(&query, "path").unwrap_or_default(), field(&query, "inline").as_deref() == Some("1"), req.headers()).await;
        }
        "/clip" if get => {
            let Some(c) = &house.clip else { return text(StatusCode::NOT_FOUND, "the clipboard is out of reach") };
            return match c.read(field(&query, "picture").is_some()).await {
                Some((kind, data)) => answer(StatusCode::OK, if kind.starts_with("image/") { &kind } else { "text/plain; charset=utf-8" }, data),
                None => text(StatusCode::NOT_FOUND, "nothing of that kind is copied"),
            };
        }
        _ if get => return house.page.part(&path[1..], &query, req.headers()),
        _ => {}
    }
    if !post {
        return text(StatusCode::METHOD_NOT_ALLOWED, "");
    }
    // whoever wants to change something has to be our own page, and say so
    if path != "/logout" && head(req.headers(), "x-rd-request") != "1" || !own_page(req.headers()) {
        return text(StatusCode::FORBIDDEN, "bad request origin");
    }
    match &*path {
        "/logout" => {
            house.door.leave(&session);
            house.hub.end(&session);
            let mut a = go_to("/login");
            set(&mut a, header::SET_COOKIE, &format!("{}=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict", login::COOKIE));
            // whatever the browser kept of us goes, too
            set(&mut a, HeaderName::from_static("clear-site-data"), "\"cache\"");
            a
        }
        "/ticket" => json(StatusCode::OK, &house.second_way(&session)),
        "/key/list" => json(StatusCode::OK, &house.door.keys().into_iter().map(|(id, k)| json!({ "id": id, "name": k.name, "since": k.since })).collect()),
        "/key/add" | "/key/drop" => {
            let origin = head(req.headers(), "origin").to_owned();
            let Some(v) = small(req).await else { return text(StatusCode::BAD_REQUEST, "that can't be read") };
            if path == "/key/drop" {
                for s in house.door.drop_key(&session, v["id"].as_str().unwrap_or(""), v["own"] == true) {
                    house.hub.end(&s);
                }
                return text(StatusCode::NO_CONTENT, "");
            }
            match house.door.add_key(&session, &v, &origin) {
                Ok(()) => text(StatusCode::NO_CONTENT, ""),
                Err(e) => text(StatusCode::BAD_REQUEST, &format!("{e:#}")),
            }
        }
        "/clip" => {
            let Some(c) = &house.clip else { return text(StatusCode::NOT_FOUND, "the clipboard is out of reach") };
            let kind = head(req.headers(), "content-type").split(';').next().unwrap_or("").to_owned();
            let Ok(body) = Limited::new(req.into_body(), crate::clip::MOST).collect().await else { return text(StatusCode::PAYLOAD_TOO_LARGE, "that is too much for the clipboard") };
            let body = body.to_bytes();
            let put = if kind.starts_with("image/") { c.put_picture(&kind, body.to_vec()).await } else { c.put_text(&String::from_utf8_lossy(&body)).await };
            match put {
                Ok(()) => {
                    house.hands.chord(&wish::keys(field(&query, "keys").unwrap_or_default().split(',').filter_map(|k| k.parse().ok())));
                    text(StatusCode::NO_CONTENT, "")
                }
                Err(e) => text(StatusCode::BAD_GATEWAY, &format!("{e:#}")),
            }
        }
        "/api/upload" => {
            let (dir, name) = (field(&query, "dir").unwrap_or_else(|| "Downloads".into()), field(&query, "name").unwrap_or_default());
            files::upload(house, &dir, &name, req.into_body()).await
        }
        _ => text(StatusCode::NOT_FOUND, "there is nothing here"),
    }
}

fn login_page(house: &House, message: &str, status: StatusCode) -> Answer {
    let mut a = answer(status, "text/html; charset=utf-8", house.page.login(message, !house.door.keys().is_empty()));
    set(&mut a, header::CONTENT_SECURITY_POLICY, page::RULES);
    a
}

async fn enter(house: &Arc<House>, req: Request<Incoming>) -> Answer {
    let https = is_https(req.headers());
    // somebody else's page may not sign this browser in (a browser too old to say where it comes from may)
    if !head(req.headers(), "origin").is_empty() && !own_page(req.headers()) {
        return text(StatusCode::FORBIDDEN, "bad request origin");
    }
    let Ok(body) = Limited::new(req.into_body(), 4096).collect().await else { return text(StatusCode::PAYLOAD_TOO_LARGE, "") };
    let form = String::from_utf8_lossy(&body.to_bytes()).into_owned();
    let password: String = field(&form, "password").unwrap_or_default().chars().take(256).collect();
    match house.door.enter(password, field(&form, "remember").is_some()).await {
        Ok(k) => keep_this(go_to("/"), k, https),
        Err(No::Wrong) => login_page(house, "Wrong password.", StatusCode::UNAUTHORIZED),
        Err(No::Locked(m)) => login_page(house, &format!("Too many wrong passwords. Try again in {m} min."), StatusCode::TOO_MANY_REQUESTS),
    }
}

/// The browser holds on to its session with this.
fn keep_this(mut a: Answer, (token, each): (String, u64), https: bool) -> Answer {
    let secure = if https { "; Secure" } else { "" };
    set(&mut a, header::SET_COOKIE, &format!("{}={token}; Path=/; Max-Age={each}; HttpOnly; SameSite=Strict{secure}", login::COOKIE));
    a
}

/// What a page says in a few words.
async fn small(req: Request<Incoming>) -> Option<serde_json::Value> {
    serde_json::from_slice(&Limited::new(req.into_body(), 16 << 10).collect().await.ok()?.to_bytes()).ok()
}

async fn enter_by_key(house: &Arc<House>, req: Request<Incoming>) -> Answer {
    let (origin, https) = (head(req.headers(), "origin").to_owned(), is_https(req.headers()));
    let Some(v) = small(req).await else { return text(StatusCode::BAD_REQUEST, "that can't be read") };
    match house.door.enter_by_key(&v, &origin) {
        Ok(Some(k)) => keep_this(text(StatusCode::NO_CONTENT, ""), k, https),
        Ok(None) => text(StatusCode::NOT_FOUND, "This device is not known here any more. Use the password once."),
        Err(e) => text(StatusCode::UNAUTHORIZED, &format!("That did not work: {e:#}.")),
    }
}

/// The browser wants to talk: from here on the connection carries messages both ways.
fn upgrade(house: &Arc<House>, mut req: Request<Incoming>, session: String) -> Answer {
    let h = req.headers();
    let key = head(h, "sec-websocket-key").to_owned();
    if key.is_empty() || !head(h, "upgrade").eq_ignore_ascii_case("websocket") {
        return text(StatusCode::BAD_REQUEST, "this is for the page's own conversation");
    }
    if !own_page(h) {
        return text(StatusCode::FORBIDDEN, "bad origin");
    }
    let (house, up) = (house.clone(), hyper::upgrade::on(&mut req));
    tokio::spawn(async move {
        if let Ok(io) = up.await {
            talk::over_websocket(house, TokioIo::new(io), session).await;
        }
    });
    let mut a = text(StatusCode::SWITCHING_PROTOCOLS, "");
    a.headers_mut().remove(header::CONTENT_TYPE);
    set(&mut a, header::CONNECTION, "Upgrade");
    set(&mut a, header::UPGRADE, "websocket");
    set(&mut a, header::SEC_WEBSOCKET_ACCEPT, &ws::accept(&key));
    a
}

/// A name for the browser's download list, in the form every browser understands.
pub fn disposition(name: &str, inline: bool) -> String {
    let plain: String = name.chars().map(|c| if (' '..='~').contains(&c) && c != '"' && c != '\\' { c } else { '_' }).collect();
    let plain = if plain.is_empty() { "download".into() } else { plain };
    format!("{}; filename=\"{plain}\"; filename*=UTF-8''{}", if inline { "inline" } else { "attachment" }, crate::util::to_url(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_page_and_others() {
        let h = |pairs: &[(&'static str, &'static str)]| {
            let mut m = HeaderMap::new();
            for (k, v) in pairs {
                m.insert(HeaderName::from_static(k), HeaderValue::from_static(v));
            }
            m
        };
        assert!(own_page(&h(&[("origin", "https://pc.example.ts.net"), ("host", "127.0.0.1:6080"), ("x-forwarded-host", "pc.example.ts.net")])));
        assert!(own_page(&h(&[("origin", "http://localhost:6080"), ("host", "localhost:6080")])));
        assert!(!own_page(&h(&[("origin", "https://evil.example"), ("host", "pc.example.ts.net")])));
        assert!(!own_page(&h(&[("origin", "https://pc.example.ts.net.evil.example"), ("host", "pc.example.ts.net")])));
        assert!(!own_page(&h(&[("host", "pc.example.ts.net")])), "somebody who does not say where they come from");
    }

    #[test]
    fn names_of_downloads() {
        assert_eq!(disposition("a \"b\".txt", false), "attachment; filename=\"a _b_.txt\"; filename*=UTF-8''a%20%22b%22.txt");
        assert_eq!(disposition("ф", true), "inline; filename=\"_\"; filename*=UTF-8''%D1%84");
    }
}
