//! Signing in with a face or a finger (WebAuthn, also called passkeys). The device keeps a key that works for this address
//! only, and only after it has recognized its owner. Here lies nothing but the public half: what is on this disk opens
//! nothing.

use crate::util::{base64, from_base64, sha256};
use anyhow::{Context as _, Result, bail};
use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How a public key of the one kind we ask for (ECDSA, P-256) begins when a browser hands it out. The point follows.
const BEFORE: [u8; 26] = [0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00];
const POINT: usize = 65;
/// What the device says with its flags: somebody touched it, and it recognized them; a new key comes along.
const RECOGNIZED: u8 = 1 | 4;
const NEW: u8 = 64;

#[derive(Clone, Serialize, Deserialize)]
pub struct Key {
    point: String,
    /// the page it was made on, and the only one it counts for
    origin: String,
    /// how often it was used, if the device counts at all
    count: u32,
    /// the device, for the list
    pub name: String,
    pub since: u64,
}

/// The name in `https://name:port`.
fn host(origin: &str) -> &str {
    let h = origin.split_once("://").map_or(origin, |o| o.1);
    h.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(h, |o| o.0)
}

/// The question this answers, if the browser made it on our own page.
pub fn question(client: &[u8], kind: &str, origin: &str) -> Result<String> {
    let c: Value = serde_json::from_slice(client).ok().context("that is no answer")?;
    if c["type"] != kind || c["origin"] != origin || c["crossOrigin"] == true {
        bail!("that was not made for this page");
    }
    Ok(c["challenge"].as_str().context("that answers nothing")?.to_owned())
}

/// What the device itself says: for this address, and by somebody it recognized. Gives the flags, the count and the rest.
fn device<'a>(data: &'a [u8], origin: &str) -> Result<(u8, u32, &'a [u8])> {
    let (Some((place, more)), Some(count)) = (data.split_first_chunk::<32>(), data.get(33..).and_then(|d| d.first_chunk::<4>())) else { bail!("the device says too little") };
    if place[..] != sha256(host(origin).as_bytes()) {
        bail!("that is for another address");
    }
    let flags = more[0];
    if flags & RECOGNIZED != RECOGNIZED {
        bail!("the device did not recognize anybody");
    }
    Ok((flags, u32::from_be_bytes(*count), &data[37..]))
}

impl Key {
    /// A new one; `id` is what the device calls it.
    pub fn new(id: &[u8], data: &[u8], public: &[u8], origin: &str, name: String, since: u64) -> Result<Key> {
        let (flags, count, rest) = device(data, origin)?;
        // (16 bytes say which kind of device it is, then come the length of the name and the name)
        let own = rest.get(16..18).and_then(|n| rest.get(18..18 + u16::from_be_bytes([n[0], n[1]]) as usize));
        if flags & NEW == 0 || id.is_empty() || own != Some(id) {
            bail!("there is no new key in it");
        }
        let point = public.strip_prefix(&BEFORE).filter(|p| p.len() == POINT).context("that kind of key is unknown here")?;
        Ok(Key { point: base64(point), origin: origin.to_owned(), count, name, since })
    }

    /// Did this device sign that, just now, for somebody it recognized?
    pub fn signed(&mut self, client: &[u8], data: &[u8], signature: &[u8], origin: &str) -> Result<()> {
        // (who doesn't use a browser can say any address, and the same name may have other pages at other ports)
        if origin != self.origin {
            bail!("that was not made for this page");
        }
        let (_, count, _) = device(data, origin)?;
        let point = from_base64(&self.point).context("the key is broken")?;
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point).verify(&[data, &sha256(client)].concat(), signature).ok().context("the signature is wrong")?;
        // (a device that counts never goes back, but a copy of it would)
        if (count, self.count) != (0, 0) && count <= self.count {
            bail!("this key was used more often before than it says");
        }
        self.count = count;
        Ok(())
    }
}

/// A device for the tests: it signs as a phone does.
#[cfg(test)]
pub mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
    use serde_json::json;

    pub const PAGE: &str = "https://pc.example.ts.net";

    pub struct Phone {
        keys: EcdsaKeyPair,
        pub id: Vec<u8>,
        pub count: u32,
        pub flags: u8,
        pub place: String,
        pub origin: String,
    }

    impl Phone {
        pub fn new() -> Phone {
            let r = SystemRandom::new();
            let p = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &r).unwrap();
            let keys = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, p.as_ref(), &r).unwrap();
            Phone { keys, id: vec![7; 20], count: 0, flags: 1 | 4, place: "pc.example.ts.net".into(), origin: PAGE.into() }
        }

        fn client(&self, kind: &str, question: &str) -> Vec<u8> {
            json!({ "type": kind, "challenge": question, "origin": self.origin, "crossOrigin": false }).to_string().into_bytes()
        }

        fn data(&self, flags: u8) -> Vec<u8> {
            [&sha256(self.place.as_bytes())[..], &[self.flags | flags], &self.count.to_be_bytes()].concat()
        }

        /// What the page sends when this phone is added.
        pub fn joins(&self, question: &str) -> Value {
            let data = [self.data(NEW), vec![0; 16], (self.id.len() as u16).to_be_bytes().to_vec(), self.id.clone(), vec![0xa5; 77]].concat();
            let public = [&BEFORE[..], self.keys.public_key().as_ref()].concat();
            json!({ "id": base64(&self.id), "client": base64(&self.client("webauthn.create", question)), "data": base64(&data), "public": base64(&public), "name": "iPhone" })
        }

        /// What it sends to get in.
        pub fn enters(&self, question: &str) -> Value {
            let (client, data) = (self.client("webauthn.get", question), self.data(0));
            let s = self.keys.sign(&SystemRandom::new(), &[&data[..], &sha256(&client)].concat()).unwrap();
            json!({ "id": base64(&self.id), "client": base64(&client), "data": base64(&data), "signature": base64(s.as_ref()) })
        }
    }

    #[test]
    fn names_in_addresses() {
        assert_eq!(host("https://pc.example.ts.net"), "pc.example.ts.net");
        assert_eq!(host("https://pc.example.ts.net:8443"), "pc.example.ts.net");
        assert_eq!(host("http://localhost:6080"), "localhost");
        assert_eq!(host(""), "");
    }

    #[test]
    fn nonsense_is_refused_and_breaks_nothing() {
        for n in 0..60 {
            assert!(device(&vec![0xff; n], PAGE).is_err());
        }
        assert!(question(b"", "webauthn.get", PAGE).is_err());
        assert!(question(b"[1,2]", "webauthn.get", PAGE).is_err());
        let p = Phone::new();
        let data = [p.data(NEW), vec![0; 16], vec![0xff, 0xff, 1]].concat();
        assert!(Key::new(&p.id, &data, &[], PAGE, String::new(), 0).is_err(), "a length that is not true");
    }
}
