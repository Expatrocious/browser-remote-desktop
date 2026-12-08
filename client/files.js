// File transfer, like Chrome Remote Desktop's "Upload file" / "Download file".
//  * Upload: pick files (or drop them on the window) -> saved in the PC's Downloads
//    folder (a notification appears on the desktop).
//  * Download: browse the PC's home folder (hidden files are never shown) and tap a file.
//    On iPhone/iPad the file is handed to the share sheet ("Save to Files"), because
//    downloads from home-screen web apps are broken on iOS.
import { icon } from './icons.js';

export function init(rd) {
  const slot = rd.ui && rd.ui.slot('files');
  if (!slot) return;
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; };
  const ico = (name) => { const s = el('span', 'ico'); s.setAttribute('aria-hidden', 'true'); s.append(icon(name, 18, 1.8)); return s; };

  // ---------- upload ----------
  const picker = el('input'); picker.type = 'file'; picker.multiple = true; picker.hidden = true;
  const progress = el('div', 'rd-progress'); progress.hidden = true;
  const bar = el('div', 'rd-progress-bar'); progress.append(bar);
  const upStatus = el('small', 'rd-hint', 'Files go to the Downloads folder on the PC.');
  const upBtn = rd.ui.button('Upload files…', () => picker.click(), 'primary');
  slot.append(el('div', 'rd-label', 'Send files to the PC'), rd.ui.btns(upBtn), progress, upStatus, picker);
  picker.addEventListener('change', () => { if (picker.files.length) upload([...picker.files]); picker.value = ''; });

  let uploading = false;
  function fmt(n) {
    if (n == null) return '';
    const u = ['B', 'KB', 'MB', 'GB']; let i = 0;
    while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
    return (i ? n.toFixed(n < 10 ? 1 : 0) : n) + ' ' + u[i];
  }
  function upload(files, dir = 'Downloads') {
    if (uploading) { rd.toast('An upload is already running'); return; }
    if (!files.length) return;
    uploading = true;
    const form = new FormData();
    let total = 0;
    for (const f of files) { form.append('file', f, f.name); total += f.size; }
    const xhr = new XMLHttpRequest();
    xhr.open('POST', '/api/upload?dir=' + encodeURIComponent(dir));
    xhr.setRequestHeader('X-RD-Request', '1');
    progress.hidden = false; bar.style.width = '0%';
    const label = files.length === 1 ? files[0].name : `${files.length} files`;
    upStatus.textContent = `Uploading ${label} (${fmt(total)})…`;
    xhr.upload.onprogress = (e) => {
      if (!e.lengthComputable) return;
      const p = Math.round(e.loaded * 100 / e.total);
      bar.style.width = p + '%';
      upStatus.textContent = `Uploading ${label}: ${p}%`;
    };
    xhr.onload = () => {
      uploading = false;
      if (xhr.status === 200) {
        let saved = [];
        try { saved = JSON.parse(xhr.responseText).saved || []; } catch (e) {}
        bar.style.width = '100%';
        upStatus.textContent = `Saved in Downloads: ${saved.join(', ')}`;
        rd.toast(`Uploaded ${saved.length === 1 ? saved[0] : saved.length + ' files'} to Downloads`);
        if (cwd === 'Downloads') list(cwd);
      } else {
        upStatus.textContent = `Upload failed (${xhr.status === 413 ? 'too large' : xhr.status || 'network'})`;
        rd.toast('Upload failed');
      }
      setTimeout(() => { progress.hidden = true; }, 1500);
    };
    xhr.onerror = () => { uploading = false; progress.hidden = true; upStatus.textContent = 'Upload failed (network)'; rd.toast('Upload failed'); };
    xhr.send(form);
  }
  rd.uploadFiles = upload;

  // drag & drop files onto the window (laptops)
  let dragDepth = 0;
  const dropHint = el('div', '', 'Drop to send to the PC’s Downloads');
  dropHint.id = 'rd-drop';
  document.body.append(dropHint);
  const hasFiles = (e) => e.dataTransfer && [...(e.dataTransfer.types || [])].includes('Files');
  window.addEventListener('dragenter', (e) => { if (!hasFiles(e)) return; e.preventDefault(); dragDepth++; dropHint.classList.add('on'); });
  window.addEventListener('dragover', (e) => { if (!hasFiles(e)) return; e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; });
  window.addEventListener('dragleave', (e) => { if (!hasFiles(e)) return; if (--dragDepth <= 0) { dragDepth = 0; dropHint.classList.remove('on'); } });
  window.addEventListener('drop', (e) => {
    if (!hasFiles(e)) return;
    e.preventDefault(); dragDepth = 0; dropHint.classList.remove('on');
    const files = [...e.dataTransfer.files];
    if (files.length) upload(files);
  });

  // ---------- browse & download ----------
  let cwd = 'Downloads';
  const crumbs = el('div', 'rd-crumbs');
  const listEl = el('div', 'rd-files');
  slot.append(el('div', 'rd-label', 'Get files from the PC'), crumbs, listEl);

  function crumb(text, dir) {
    const b = el('button', 'rd-crumb', text); b.type = 'button';
    b.addEventListener('click', () => list(dir));
    return b;
  }
  async function list(dir) {
    listEl.replaceChildren(el('small', 'rd-hint', 'Loading…'));
    try {
      const r = await fetch('/api/files?dir=' + encodeURIComponent(dir), { cache: 'no-store' });
      if (!r.ok) throw new Error(r.status);
      const d = await r.json();
      cwd = d.dir;
      crumbs.replaceChildren(crumb('Home', ''));
      let acc = '';
      for (const part of (d.dir ? d.dir.split('/') : [])) {
        acc = acc ? acc + '/' + part : part;
        crumbs.append(el('span', 'rd-sep', '/'), crumb(part, acc));
      }
      listEl.replaceChildren();
      if (d.parent !== null && d.parent !== undefined) {
        const up = el('button', 'rd-file dir'); up.type = 'button';
        up.append(ico('folderUp'), el('span', 'name', 'Up'));
        up.addEventListener('click', () => list(d.parent));
        listEl.append(up);
      }
      if (!d.entries.length) listEl.append(el('small', 'rd-hint', 'This folder is empty.'));
      for (const f of d.entries) {
        const b = el('button', 'rd-file' + (f.dir ? ' dir' : '')); b.type = 'button';
        const meta = f.dir ? '' : `${fmt(f.size)} · ${new Date(f.mtime * 1000).toLocaleDateString()}`;
        b.append(ico(f.dir ? 'folder' : 'file'), el('span', 'name', f.name), el('span', 'meta', meta));
        const path = (d.dir ? d.dir + '/' : '') + f.name;
        b.addEventListener('click', () => f.dir ? list(path) : download(path, f.name, f.size));
        listEl.append(b);
      }
      if (d.truncated) listEl.append(el('small', 'rd-hint', 'Showing the first 500 items.'));
    } catch (e) {
      listEl.replaceChildren(el('small', 'rd-hint', 'Could not open this folder.'));
      if (dir !== '') crumbs.replaceChildren(crumb('Home', ''));
    }
  }

  async function download(path, name, size) {
    const url = '/api/download?path=' + encodeURIComponent(path);
    if (rd.isIOS && navigator.canShare) {
      // iOS: fetch, then share from a fresh tap (share needs a recent user gesture)
      rd.toast(`Preparing ${name}…`, 60000);
      try {
        const r = await fetch(url, { cache: 'no-store' });
        if (!r.ok) throw new Error(r.status);
        const blob = await r.blob();
        const file = new File([blob], name, { type: blob.type || 'application/octet-stream' });
        if (navigator.canShare({ files: [file] })) {
          rd.toast(`${name} is ready`, 15000, { label: 'Save…', run: () => navigator.share({ files: [file] }).catch(() => {}) });
          return;
        }
      } catch (e) {
        rd.toast('Download failed');
        return;
      }
    }
    const a = document.createElement('a');
    a.href = url; a.download = name; a.rel = 'noopener';
    document.body.append(a); a.click(); a.remove();
    rd.toast(`Downloading ${name}${size ? ' (' + fmt(size) + ')' : ''}`);
  }

  rd.on('panel', ({ open }) => { if (open) list(cwd); });
}
