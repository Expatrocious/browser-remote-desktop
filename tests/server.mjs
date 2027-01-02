// Our server for the tests, with a password, state and home folder of its own.
import { spawn, execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { until } from './browser.mjs';

export const REPO = join(dirname(fileURLToPath(import.meta.url)), '..');
export const PROGRAM = process.env.RD_PROGRAM || join(REPO, 'target/release/remote-desktop');
export const LAB = process.env.RD_LAB || join(homedir(), 'Projects/omarchy-home/bin/desktop-lab');
export const PASSWORD = 'correct horse battery';

// (what has to stand before the lab's commands where we have rights it would not take, see line.sh)
const plain = (process.env.RD_PLAIN || '').split(' ').filter(Boolean);
export const lab = (...a) => { const c = [...plain, LAB, ...a]; return execFileSync(c[0], c.slice(1), { encoding: 'utf8' }); };

export class Server {
  // inLab: it shows the lab's desktop; otherwise none
  // env: what else it finds in its surroundings, or a function of its folder that gives that
  static async start({ port = 6191, inLab = true, env = {}, page, near = [] } = {}) {
    const s = new Server();
    s.dir = mkdtempSync(join(process.env.RD_TMP || tmpdir(), 'rd-server-'));
    mkdirSync(join(s.dir, 'home/Downloads'), { recursive: true });
    writeFileSync(join(s.dir, 'password'), JSON.stringify({ n: 32768, r: 8, p: 1, salt: 'AAECAwQFBgcICQoLDA0ODw==', hash: 'xy6UCICz8Vv/P6JqOkkUD4DOmhxN0tXSe6sQAUBxupQ=' }));
    if (typeof env === 'function') env = env(s.dir);
    await s.run({ port, inLab, env, page, near });
    return s;
  }
  // (again in the same folder, after `end`)
  async run(how = this.how) {
    const s = this, { port, inLab, env, page, near } = this.how = how;
    // (outside the lab it must never find the real desktop by itself)
    const own = { ...(inLab ? {} : { WAYLAND_DISPLAY: 'nowhere', HYPRLAND_INSTANCE_SIGNATURE: 'nowhere', DISPLAY: '' }), RD_OWN_SESSION: '1', RD_DIRECT: 'off', RD_PORT: port, RD_HASH_FILE: join(s.dir, 'password'), RD_STATE: join(s.dir, 'state'), RD_HOME: join(s.dir, 'home'), ...(page ? { RD_PAGE: page } : {}), ...env };
    const command = [...near, ...(inLab ? [LAB, 'run', 'env', ...Object.entries(own).map(([k, v]) => `${k}=${v}`), PROGRAM, 'serve'] : [PROGRAM, 'serve'])];
    s.proc = spawn(command[0], command.slice(1), { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, ...(inLab ? {} : own) }, detached: true });
    s.said = '';
    for (const o of [s.proc.stdout, s.proc.stderr]) o.on('data', (d) => { s.said += d; if (process.env.RD_TELL) process.stderr.write(d); });
    s.url = `http://127.0.0.1:${port}`;
    // (`near`: what has to stand before the command to run it at the near end of a pretended line, see line.sh)
    if (near.length) await until('the server', () => /remote desktop on/.test(s.said));
    else await until('the server', async () => (await fetch(s.url + '/session')).status === 401);
  }
  async end() {
    try { process.kill(-this.proc.pid, 'SIGTERM'); } catch { /* it is gone */ }
    await new Promise((r) => { this.proc.exitCode !== null ? r() : this.proc.on('exit', r); setTimeout(r, 1500).unref(); });
  }
  async stop() { await this.end(); rmSync(this.dir, { recursive: true, force: true }); }
}
