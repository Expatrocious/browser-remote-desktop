import { IOS, make } from './util.js';

// Files both ways: into the computer's Downloads, and out of its home folder.

export const size = (n) => {
  if (n === null || n === undefined) return '';
  let i = 0;
  while (n >= 1000 && i < 3) { n /= 1000; i++; }
  return `${i && n < 10 ? n.toFixed(1) : Math.round(n)} ${['B', 'KB', 'MB', 'GB'][i]}`;
};

export class Files {
  constructor(rd) {
    this.rd = rd;
    this.waiting = [];
    this.at = 'Downloads';
    this.pick = make('input', { type: 'file', hidden: true });
    this.pick.multiple = true;
    this.pick.addEventListener('change', () => { this.upload([...this.pick.files]); this.pick.value = ''; });
    const drop = make('div#drop', {}, make('span', {}, 'Drop to send to the computer'));
    document.body.append(this.pick, drop);
    let deep = 0;
    const has = (e) => [...(e.dataTransfer?.types || [])].includes('Files');
    const on = (t, f) => addEventListener(t, (e) => { if (has(e)) { e.preventDefault(); f(e); } });
    on('dragenter', () => { deep++; drop.classList.add('on'); });
    on('dragover', (e) => { e.dataTransfer.dropEffect = 'copy'; });
    on('dragleave', () => { if (--deep <= 0) { deep = 0; drop.classList.remove('on'); } });
    on('drop', (e) => { deep = 0; drop.classList.remove('on'); this.upload([...e.dataTransfer.files]); });
  }

  choose() { this.pick.click(); }

  async upload(files) {
    this.waiting.push(...files);
    if (this.busy || !this.waiting.length) return;
    this.busy = true;
    const saved = [];
    let n = 0, failed = null;
    while (this.waiting.length && !failed) {
      const f = this.waiting.shift(), of = this.waiting.length + n + 1;
      n++;
      const name = of > 1 ? `${f.name} (${n} of ${of})` : f.name;
      const say = (p) => this.rd.toast(`Sending ${name}: ${p} %`, 60000);
      if (f.size > 300000) say(0);
      try { saved.push(await this.put(f, say)); } catch (e) { failed = `${f.name} was not sent: ${e.message}`; }
    }
    this.busy = false;
    if (failed) { this.waiting = []; this.rd.toast(failed, 5000); } else this.rd.toast(saved.length === 1 ? `${saved[0]} is in Downloads` : `${saved.length} files are in Downloads`, 3500);
    this.changed?.();
  }

  // (a browser only tells how far it is with the old kind of request)
  put(f, say) {
    return new Promise((yes, no) => {
      const x = new XMLHttpRequest();
      let last = 0;
      x.open('POST', `/api/upload?dir=Downloads&name=${encodeURIComponent(f.name || 'file')}`);
      x.setRequestHeader('X-RD-Request', '1');
      x.setRequestHeader('Content-Type', 'application/octet-stream');
      x.upload.onprogress = (e) => { const p = Math.round(e.loaded * 100 / (e.total || 1)); if (p !== last) { last = p; say(p); } };
      x.onload = () => { if (x.status === 200) yes(JSON.parse(x.responseText).saved); else no(new Error(x.responseText || `error ${x.status}`)); };
      x.onerror = () => no(new Error('the connection broke'));
      x.send(f);
    });
  }

  async list(dir) {
    const r = await fetch('/api/files?dir=' + encodeURIComponent(dir), { cache: 'no-store' });
    if (!r.ok) throw new Error(await r.text());
    const d = await r.json();
    this.at = d.dir;
    return d;
  }

  async get(path, name, bytes) {
    const from = '/api/download?path=' + encodeURIComponent(path), { toast } = this.rd;
    if (IOS && navigator.canShare && bytes < 1.5e9) {
      // an app on the home screen can't download: the file goes to the share sheet ("Save to Files"), which wants a tap
      toast(`Getting ${name}`, 120000);
      try {
        const r = await fetch(from, { cache: 'no-store' });
        if (!r.ok) throw new Error(await r.text());
        const data = await r.blob(), file = new File([data], name, { type: data.type || 'application/octet-stream' });
        if (navigator.canShare({ files: [file] })) { toast(`${name} is here`, 20000, { label: 'Save…', run: () => navigator.share({ files: [file] }).catch(() => {}) }); return; }
      } catch (e) { toast(`It did not arrive: ${e.message}`, 4000); return; }
    }
    const a = make('a', { href: from, download: name, rel: 'noopener' });
    document.body.append(a);
    a.click();
    a.remove();
    toast(`Downloading ${name}`);
  }
}
