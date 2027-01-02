import { Bell, IOS, MAC } from './util.js';

// Signing in with a face or a finger instead of the password (WebAuthn). This device keeps a key that works for this
// address only; the computer knows nothing but its public half. Here it is turned on and off, login.html uses it.

const PHONE = /iPhone/.test(navigator.userAgent);
// What people call it on this device (iPhones with a button below the screen have a shorter one; `screen` alone is ours).
export const FACE = PHONE ? (Math.max(self.screen.width, self.screen.height) > 740 ? 'Face ID' : 'Touch ID') : IOS ? 'Face ID or Touch ID' : MAC ? 'Touch ID' : 'face or fingerprint';
const DEVICE = PHONE ? 'iPhone' : IOS ? 'iPad' : MAC ? 'Mac' : /Android/.test(navigator.userAgent) ? 'Android' : /Windows/.test(navigator.userAgent) ? 'Windows' : 'Linux';
// (the page that asks for the password looks there, too)
const MINE = 'rd.key';
const toText = (b) => btoa(String.fromCharCode(...new Uint8Array(b))).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
const toBytes = (t) => Uint8Array.from(atob(t.replaceAll('-', '+').replaceAll('_', '/')), (c) => c.charCodeAt(0));

export class Face extends Bell {
  constructor() {
    super();
    this.all = [];
    // (a key belongs to a name: behind a mere number there is none)
    if (!self.PublicKeyCredential || !isSecureContext || /^[\d.]+$|:/.test(location.hostname)) return;
    PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable().then((yes) => { this.there = yes; this.ring('change'); }, () => {});
  }

  get mine() { try { return localStorage.getItem(MINE); } catch { return null; } }
  set mine(id) { try { id ? localStorage.setItem(MINE, id) : localStorage.removeItem(MINE); } catch { /* then it asks for the password */ } this.ring('change'); }

  async post(what, body = {}) {
    const r = await fetch('/key/' + what, { method: 'POST', headers: { 'x-rd-request': '1', 'content-type': 'application/json' }, body: JSON.stringify(body) });
    if (!r.ok) throw new Error(await r.text() || r.status);
    return r.status === 204 ? null : r.json();
  }

  // Safari only looks for a face right at the tap. So what has to come from the computer is fetched before it.
  async ready() {
    const [asked, all] = await Promise.all([this.post('ask'), this.post('list')]);
    Object.assign(this, { question: asked.question, asked: performance.now(), all });
    // (taken away from elsewhere, or there is another password)
    if (this.mine && !all.some((k) => k.id === this.mine)) this.mine = null;
    this.ring('change');
  }

  async learn() {
    if (!this.question || performance.now() - this.asked > 500000) await this.ready();
    const question = toBytes(this.question), words = new TextEncoder();
    this.question = null;
    let made;
    try {
      made = await navigator.credentials.create({ publicKey: {
        challenge: question, rp: { name: 'Remote desktop' }, user: { id: words.encode('remote-desktop'), name: location.hostname.split('.')[0], displayName: location.hostname.split('.')[0] },
        pubKeyCredParams: [{ type: 'public-key', alg: -7 }], attestation: 'none', timeout: 120000,
        authenticatorSelection: { authenticatorAttachment: 'platform', residentKey: 'required', requireResidentKey: true, userVerification: 'required' },
      } });
      const r = made.response;
      // (a device has one key for each computer: the one before, if there was one, opens nothing any more)
      await this.post('add', { instead: this.mine || '', id: made.id, client: toText(r.clientDataJSON), data: toText(r.getAuthenticatorData()), public: toText(r.getPublicKey()), name: DEVICE });
    } finally { this.ready().catch(() => {}); }
    this.mine = made.id;
  }

  async forget(id = this.mine) {
    await this.post('drop', { id, own: id === this.mine });
    if (id === this.mine) this.mine = null;
    await this.ready();
  }
}
