// The page is sent as one piece: every name at the top of a module must be the only one of its kind.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const root = new URL('../../', import.meta.url).pathname, rust = readFileSync(`${root}src/serve/page.rs`, 'utf8');
const names = [...rust.match(/const SCRIPTS[^=]*= \[([\s\S]*?)\]/)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
const all = 'const PAGE = "x";\n' + names.map((f) => readFileSync(`${root}page/${f}`, 'utf8').split('\n').filter((l) => !l.startsWith('import ')).map((l) => l.replace(/^export /, '')).join('\n')).join('\n');
const box = mkdtempSync(join(tmpdir(), 'rd-bundle-')), file = join(box, 'all.mjs');
try {
  writeFileSync(file, all);
  execFileSync('node', ['--check', file], { stdio: ['ignore', 'ignore', 'pipe'] });
  // (a name that is imported from a module that hasn't got it shows only when it is used)
  for (const f of names) {
    for (const m of readFileSync(`${root}page/${f}`, 'utf8').matchAll(/^import \{([^}]+)\} from '\.\/([^']+)'/gm)) {
      const there = readFileSync(`${root}page/${m[2]}`, 'utf8');
      for (const n of m[1].split(',').map((x) => x.trim()).filter(Boolean)) if (!new RegExp(`^export (const|let|class|function|async function) ${n.replace('$', '\\$')}(?![\\w$])|^export const [^\\n]*[ ,]${n.replace('$', '\\$')} =`, 'm').test(there)) { console.log(`${f}: ${m[2]} has no ${n}`); process.exitCode = 1; }
    }
  }
  console.log(`${process.exitCode ? 'NOT ' : ''}ok: ${names.length} modules, ${Math.round(all.length / 1024)} KB`);
} catch (e) {
  console.log(String(e.stderr || e).split('\n').slice(0, 6).join('\n'));
  process.exitCode = 1;
} finally { rmSync(box, { recursive: true }); }
