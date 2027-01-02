//! The direct way: WebTransport, straight from the page to this program, without a web server in between. On it a lost
//! packet holds up only what it belongs to, small urgent things need not wait in any line, and it does not start slowly
//! again after every pause. The page begins over the ordinary way and changes over when this one works.
//!
//! It is open on the computer's address in the tailnet only, with the certificate Tailscale gets for its name, and lets
//! in who shows a ticket: that is only given to a page that is signed in, works once and soon runs out.

use super::House;
use super::talk::{Out, Talk};
use crate::util::{base64, field, lock, sha256};
use anyhow::{Context as _, Result, bail};
use quinn::congestion::{Controller, ControllerFactory};
use quinn::crypto::rustls::QuicServerConfig;
use quinn::{Connection, Endpoint, RecvStream, SendStream};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject as _};
use serde_json::{Value, json};
use std::any::Any;
use std::net::{IpAddr, SocketAddr};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::time::timeout;
use web_transport_proto::{ConnectRequest, ConnectResponse, Frame, Settings, StreamUni, VarInt};

/// The usual port, beside the one of the page.
const PORT: u16 = 6081;
/// Setting up may take this long.
const PATIENCE: Duration = Duration::from_secs(6);
/// A message is never longer than this.
const MOST: usize = 2 << 20;

/// What a page needs to know to come this way.
struct Address {
    /// the name in the certificate; empty: any, the page knows the certificate by its hash
    name: String,
    port: u16,
    hash: Option<String>,
}

#[derive(Default)]
pub struct Direct(Mutex<Option<Address>>);

impl Direct {
    /// The port it is open at, if it is.
    pub fn port(&self) -> Option<u16> {
        lock(&self.0).as_ref().map(|a| a.port)
    }

    /// For one page, once.
    pub fn ticket(&self, house: &House, session: &str) -> Value {
        match &*lock(&self.0) {
            Some(a) => json!({ "name": a.name, "port": a.port, "hash": a.hash, "ticket": house.door.ticket(session) }),
            None => Value::Null,
        }
    }
}

/// How much may be on its way is decided by the conversation, which knows the line (line.rs). QUIC only has to keep out of
/// its way, and tell what got lost.
#[derive(Default)]
struct Shared {
    window: AtomicU64,
    sent: AtomicU64,
    lost: AtomicU64,
}

#[derive(Clone)]
struct Ours(Arc<Shared>);

impl ControllerFactory for Shared {
    fn build(self: Arc<Self>, _: Instant, _: u16) -> Box<dyn Controller> {
        // (every connection its own)
        Box::new(Ours(Arc::new(Shared { window: AtomicU64::new(FLOOR), ..Shared::default() })))
    }
}

const FLOOR: u64 = 192 * 1024;

impl Controller for Ours {
    fn on_sent(&mut self, _: Instant, bytes: u64, _: u64) {
        self.0.sent.fetch_add(bytes, Relaxed);
    }

    fn on_congestion_event(&mut self, _: Instant, _: Instant, _: bool, lost: u64) {
        self.0.lost.fetch_add(lost, Relaxed);
    }

    fn on_mtu_update(&mut self, _: u16) {}

    fn window(&self) -> u64 {
        self.0.window.load(Relaxed)
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        FLOOR
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

// (ring needs nothing but a C compiler to build)
#[allow(deprecated)]
fn config(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<quinn::ServerConfig> {
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])?.with_no_client_auth().with_single_cert(chain, key)?;
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let mut c = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    let mut t = quinn::TransportConfig::default();
    let mut mtu = quinn::MtuDiscoveryConfig::default();
    // (Tailscale's own packets carry 1280 bytes)
    mtu.upper_bound(1252);
    t.max_idle_timeout(Some(Duration::from_secs(20).try_into()?)).mtu_discovery_config(Some(mtu)).datagram_send_buffer_size(128 * 1024)
        .datagram_receive_buffer_size(Some(256 * 1024)).max_concurrent_bidi_streams(8u32.into()).max_concurrent_uni_streams(8u32.into())
        .congestion_controller_factory(Arc::new(Shared::default())).send_fairness(false);
    c.transport_config(Arc::new(t));
    Ok(c)
}

/// A certificate of our own, for tests: the page is told its hash. (Browsers take such only if they last two weeks at most.)
fn own_certificate() -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>, String)> {
    let mut p = rcgen::CertificateParams::new(vec!["localhost".to_owned()])?;
    let now = rcgen::date_time_ymd(1970, 1, 1) + Duration::from_secs(crate::util::clock());
    (p.not_before, p.not_after) = (now - Duration::from_secs(3600), now + Duration::from_secs(12 * 86_400));
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
    let cert = p.self_signed(&key)?;
    let hash = base64(&sha256(cert.der()));
    Ok((vec![cert.der().clone()], PrivatePkcs8KeyDer::from(key.serialize_der()).into(), hash))
}

async fn tailscale(args: &[&str]) -> Result<Vec<u8>> {
    let mut c = tokio::process::Command::new("tailscale");
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let out = timeout(Duration::from_secs(90), c.spawn().context("tailscale is not installed")?.wait_with_output()).await.context("tailscale does not answer")??;
    if !out.status.success() {
        bail!("tailscale {} did not work", args.first().unwrap_or(&""));
    }
    Ok(out.stdout)
}

/// Where others can reach this computer, and the certificate for its name there.
async fn where_to() -> Result<(Vec<IpAddr>, String, quinn::ServerConfig)> {
    let s: Value = serde_json::from_slice(&tailscale(&["status", "--json", "--peers=false"]).await?)?;
    let name = s["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_owned();
    let all: Vec<IpAddr> = s["Self"]["TailscaleIPs"].as_array().into_iter().flatten().filter_map(|i| i.as_str()?.parse().ok()).collect();
    if s["BackendState"] != "Running" || name.is_empty() || all.is_empty() {
        bail!("Tailscale is not connected");
    }
    let pem = tailscale(&["cert", "--cert-file=-", "--key-file=-", &name]).await?;
    let chain = CertificateDer::pem_slice_iter(&pem).collect::<Result<Vec<_>, _>>().map_err(|e| anyhow::anyhow!("the certificate: {e}"))?;
    let key = PrivateKeyDer::from_pem_slice(&pem).map_err(|e| anyhow::anyhow!("the certificate's key: {e}"))?;
    Ok((all, name, config(chain, key)?))
}

fn open(house: &Arc<House>, at: SocketAddr, config: quinn::ServerConfig) -> Result<Endpoint> {
    let e = Endpoint::server(config, at).with_context(|| format!("port {}", at.port()))?;
    let (house, door) = (house.clone(), e.clone());
    tokio::spawn(async move {
        while let Some(i) = door.accept().await {
            let house = house.clone();
            tokio::spawn(async move {
                // (who has no ticket, or goes away in the middle, is nothing to tell anybody)
                let _ = come_in(house, i).await;
            });
        }
    });
    Ok(e)
}

/// Keeps this way open as long as the program runs. Without Tailscale there is none, and everything goes the other way.
pub async fn keep(house: Arc<House>) {
    match std::env::var("RD_DIRECT").as_deref() {
        Ok("off") => return,
        Ok(at) => {
            let made = at.parse::<SocketAddr>().map_err(anyhow::Error::from).and_then(|at| {
                let (chain, key, hash) = own_certificate()?;
                let e = open(&house, at, config(chain, key)?)?;
                *lock(&house.direct.0) = Some(Address { name: String::new(), port: at.port(), hash: Some(hash) });
                Ok(e)
            });
            match made {
                Ok(_open) => return std::future::pending().await,
                Err(e) => return eprintln!("direct way: {e:#}"),
            }
        }
        Err(_) => {}
    }
    let (mut doors, mut why, mut wait): (Vec<(IpAddr, Endpoint)>, String, u64) = (Vec::new(), String::new(), 10);
    loop {
        let made = async {
            let (all, name, config) = where_to().await?;
            doors.retain(|d| all.contains(&d.0));
            for ip in all {
                match doors.iter().find(|d| d.0 == ip) {
                    // (the certificate is renewed every few weeks)
                    Some(d) => d.1.set_server_config(Some(config.clone())),
                    None => doors.push((ip, open(&house, (ip, PORT).into(), config.clone())?)),
                }
            }
            *lock(&house.direct.0) = Some(Address { name, port: PORT, hash: None });
            Ok::<_, anyhow::Error>(())
        };
        match made.await {
            Ok(()) => {
                why.clear();
                wait = 10;
                tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
            }
            Err(e) => {
                let now = format!("{e:#}");
                if now != why {
                    eprintln!("direct way: {now} (pages use the ordinary one)");
                    why = now;
                }
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(600);
            }
        }
    }
}

fn varint(v: VarInt) -> Vec<u8> {
    let mut b = Vec::with_capacity(8);
    v.encode(&mut b);
    b
}

async fn number(r: &mut RecvStream) -> Result<u64> {
    Ok(VarInt::read(r).await.map_err(|_| anyhow::anyhow!("it ended"))?.into_inner())
}

async fn come_in(house: Arc<House>, incoming: quinn::Incoming) -> Result<()> {
    let conn = timeout(PATIENCE, incoming).await??;
    let mut control = conn.open_uni().await?;
    let mut settings = Settings::default();
    settings.enable_webtransport(1);
    settings.write(&mut control).await?;
    // What the browser says about HTTP/3 itself is of no interest here, but it has to be taken in.
    let c = conn.clone();
    let rest = tokio::spawn(async move {
        while let Ok(mut s) = c.accept_uni().await {
            tokio::spawn(async move { while let Ok(Some(_)) = s.read_chunk(16 * 1024, false).await {} });
        }
    });
    let done = async {
        let (mut yes, mut asked) = timeout(PATIENCE, conn.accept_bi()).await??;
        let r = timeout(PATIENCE, ConnectRequest::read(&mut asked)).await??;
        let q = r.url.query().unwrap_or("");
        let talk = field(q, "ticket").and_then(|t| house.door.redeem(&t)).and_then(|session| {
            let id = field(q, "talk")?.parse().ok()?;
            house.hub.find(id).filter(|t| t.session == session)
        });
        let Some(talk) = talk else {
            ConnectResponse::new(hyper::StatusCode::FORBIDDEN).write(&mut yes).await?;
            let _ = yes.finish();
            tokio::time::sleep(Duration::from_millis(300)).await;
            bail!("no valid ticket");
        };
        ConnectResponse::new(hyper::StatusCode::OK).write(&mut yes).await?;
        converse(&house, &talk, &conn, asked, u64::from(yes.id())).await
    };
    let end = done.await;
    rest.abort();
    conn.close(0u32.into(), b"");
    drop(control);
    end
}

/// Reads messages, each with its length in front.
struct Messages(RecvStream, Vec<u8>);

impl Messages {
    async fn next(&mut self) -> Result<&[u8]> {
        let mut n = [0; 4];
        self.0.read_exact(&mut n).await?;
        let n = u32::from_le_bytes(n) as usize;
        if n > MOST {
            bail!("too long");
        }
        self.1.resize(n, 0);
        self.0.read_exact(&mut self.1).await?;
        Ok(&self.1)
    }
}

async fn put(s: &mut SendStream, m: &[u8]) -> Result<()> {
    s.write_all(&[&(m.len() as u32).to_le_bytes()[..], m].concat()).await?;
    Ok(())
}

/// The conversation from the moment the page is let in until one side leaves.
async fn converse(house: &Arc<House>, talk: &Arc<Talk>, conn: &Connection, mut asked: RecvStream, session: u64) -> Result<()> {
    let id = varint(VarInt::from_u64(session)?);
    // the page opens a stream for its words as soon as it sees that this way works
    let (mut words, mut heard) = timeout(PATIENCE, conn.accept_bi()).await??;
    if number(&mut heard).await? != Frame::WEBTRANSPORT.0.into_inner() || number(&mut heard).await? != session {
        bail!("not a stream of this session");
    }
    words.set_priority(2)?;
    let mut pictures = conn.open_uni().await?;
    pictures.set_priority(1)?;
    pictures.write_all(&[varint(StreamUni::WEBTRANSPORT.0), id].concat()).await?;
    let quarter = varint(VarInt::from_u64(session / 4)?);
    let shared = conn.congestion_state().into_any().downcast::<Ours>().map(|o| o.0).unwrap_or_default();

    let way = talk.take_over(true);
    let hear = async {
        let mut m = Messages(heard, Vec::new());
        loop {
            talk.hear(house, m.next().await?);
        }
        #[allow(unreachable_code)]
        Ok::<_, anyhow::Error>(())
    };
    let hear_loose = async {
        loop {
            let mut d = conn.read_datagram().await?;
            if VarInt::decode(&mut d).is_ok_and(|q| q.into_inner() == session / 4) {
                talk.hear(house, &d);
            }
        }
        #[allow(unreachable_code)]
        Ok::<_, anyhow::Error>(())
    };
    let say = async {
        loop {
            while let Some(Out::Small { data, loose }) = talk.next_small(&way) {
                if loose && conn.max_datagram_size().is_some_and(|m| data.len() + quarter.len() <= m) {
                    conn.send_datagram([&quarter[..], &data].concat().into())?;
                } else {
                    put(&mut words, &data).await?;
                }
            }
            talk.rung(&way).await;
        }
        #[allow(unreachable_code)]
        Ok::<_, anyhow::Error>(())
    };
    let show = async {
        loop {
            while let Some(p) = talk.next_piece(&way) {
                // (twice what the line carries: what waits here can't be overtaken any more, and what was sent is only
                // held back where nothing else would hold it)
                shared.window.store((lock(&talk.line).window() * 2).max(FLOOR), Relaxed);
                put(&mut pictures, &p).await?;
            }
            talk.rung_piece(&way).await;
        }
        #[allow(unreachable_code)]
        Ok::<_, anyhow::Error>(())
    };
    let ends = async { while let Ok(Some(_)) = asked.read_chunk(4096, true).await {} };
    tokio::select! {
        _ = hear => {}, _ = hear_loose => {}, _ = say => {}, _ = show => {}, _ = ends => {}, _ = watch_losses(talk, &shared) => {}, _ = talk.beat(house) => {},
        _ = talk.over.notified() => {}
    }
    if talk.is_on(&way) {
        house.end(talk);
    }
    Ok(())
}

/// A line that throws things away is overrun, even if nothing waits in it.
async fn watch_losses(talk: &Talk, shared: &Shared) {
    let (mut sent, mut lost) = (0, 0);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (s, l) = (shared.sent.load(Relaxed), shared.lost.load(Relaxed));
        if s - sent > 60_000 {
            lock(&talk.line).lost((l - lost) as f64 / (s - sent) as f64);
            (sent, lost) = (s, l);
        }
    }
}

