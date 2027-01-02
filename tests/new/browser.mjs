// A browser for the tests: headless Chromium, steered over its debugging connection. Nothing to install.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function until(what, f, ms = 8000) {
  const end = Date.now() + ms;
  for (let last; ;) {
    try { last = await f(); if (last) return last; } catch (e) { last = e; }
    if (Date.now() > end) throw new Error(`waited in vain: ${what} (${last?.message ?? last})`);
    await sleep(25);
  }
}

export class Browser {
  static async start({ args = [], env = {}, command = ['chromium'], hard = false } = {}) {
    const b = new Browser();
    b.dir = mkdtempSync(join(tmpdir(), 'rd-browser-'));
    b.proc = spawn(command[0], [...command.slice(1), '--headless=new', '--remote-debugging-port=0', `--user-data-dir=${b.dir}`, '--no-first-run',
      '--password-store=basic', '--disable-extensions', '--autoplay-policy=no-user-gesture-required', '--mute-audio', '--use-gl=angle', '--use-angle=gl-egl', '--ignore-gpu-blocklist', '--enable-gpu', ...(hard ? [] : ['--disable-accelerated-video-decode']), ...args, 'about:blank'],
    { stdio: ['ignore', 'ignore', 'pipe'], env: { ...process.env, ...env } });
    const url = await new Promise((yes, no) => {
      let all = '';
      b.proc.stderr.on('data', (d) => { all += d; const m = /DevTools listening on (ws:\S+)/.exec(all); if (m) yes(m[1]); });
      b.proc.on('exit', () => no(new Error('the browser ended: ' + all.slice(-500))));
      setTimeout(() => no(new Error('the browser does not start')), 20000).unref();
    });
    b.ws = new WebSocket(url);
    await new Promise((yes, no) => { b.ws.onopen = yes; b.ws.onerror = no; });
    b.n = 0;
    b.open = new Map();
    b.ears = [];
    b.ws.onmessage = (e) => {
      const m = JSON.parse(e.data);
      if (m.id) { const q = b.open.get(m.id); b.open.delete(m.id); m.error ? q.no(new Error(m.error.message)) : q.yes(m.result); } else for (const f of b.ears) f(m);
    };
    return b;
  }

  say(method, params = {}, sessionId) {
    const id = ++this.n;
    return new Promise((yes, no) => { this.open.set(id, { yes, no }); this.ws.send(JSON.stringify({ id, method, params, sessionId })); });
  }

  // phone: {w, h, dots} makes it one, with fingers
  async page(url, { w = 1280, h = 800, dots = 1, phone = false, before = '' } = {}) {
    const { browserContextId } = await this.say('Target.createBrowserContext');
    const { targetId } = await this.say('Target.createTarget', { url: 'about:blank', browserContextId });
    const { sessionId } = await this.say('Target.attachToTarget', { targetId, flatten: true });
    const p = new Page(this, sessionId, targetId);
    this.ears.push((m) => { if (m.sessionId === sessionId) p.hear(m); });
    await Promise.all([p.say('Page.enable'), p.say('Runtime.enable'), p.say('Network.enable'), p.say('Log.enable')]);
    await p.say('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: dots, mobile: phone });
    if (phone) {
      await p.say('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
      await p.say('Emulation.setUserAgentOverride', { userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3 Mobile/15E148 Safari/604.1' });
    }
    if (before) await p.say('Page.addScriptToEvaluateOnNewDocument', { source: before });
    await p.go(url);
    return p;
  }

  async stop() {
    try { await Promise.race([this.say('Browser.close'), sleep(2000)]); } catch { /* it is gone */ }
    this.proc.kill();
    await sleep(100);
    rmSync(this.dir, { recursive: true, force: true, maxRetries: 5 });
  }
}

export class Page {
  constructor(browser, session, target) { Object.assign(this, { browser, session, target, log: [], errors: [] }); }
  say(method, params) { return this.browser.say(method, params, this.session); }
  hear(m) {
    if (m.method === 'Runtime.consoleAPICalled') this.log.push(m.params.args.map((a) => a.value ?? a.description).join(' '));
    if (m.method === 'Runtime.exceptionThrown') this.errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text);
    if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') this.errors.push(`${m.params.entry.text} ${m.params.entry.url || ''}`);
    if (m.method === 'Page.loadEventFired') this.loaded = true;
  }
  async go(url) {
    this.loaded = false;
    const r = await this.say('Page.navigate', { url });
    if (r.errorText) throw new Error(r.errorText);
    await until('the page to load', () => this.loaded, 15000);
  }
  async run(f, ...args) {
    const expression = typeof f === 'string' ? f : `(${f})(...${JSON.stringify(args)})`;
    const r = await this.say('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  }
  wait(what, f, ms, ...args) { return until(what, () => this.run(f, ...args), ms); }
  async shot(file) {
    const { data } = await this.say('Page.captureScreenshot', { format: 'png' });
    (await import('node:fs')).writeFileSync(file, Buffer.from(data, 'base64'));
  }
  touch(type, points) { return this.say('Input.dispatchTouchEvent', { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) }); }
  mouse(type, x, y, more = {}) { return this.say('Input.dispatchMouseEvent', { type, x, y, ...more }); }
  async login(url, password) {
    await this.go(url + '/login');
    await this.run((p) => { document.querySelector('input[type=password]').value = p; document.querySelector('form').requestSubmit(); }, password);
    await until('the desktop page', () => this.run(() => location.pathname === '/' && document.readyState === 'complete'), 10000);
  }
}
