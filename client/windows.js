// Show all windows, Mac Mission Control style (12/1, user request).
//
// Opens the desktop's own overview (live thumbnails of every window) through the bridge
// (/api/overview). While it is up, the phone shows the whole desktop. The pointer works the
// same as everywhere else: drag to move it, tap to click where it already is. When a window
// is picked, the phone frames that window; closed without picking one, the view goes back.
//
// Open it from the top of the session menu, or swipe up with four fingers. The same button
// and the same swipe close it. No extra button on the picture: that covered the workspace strip.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function init(rd) {
  let available = null, busy = false, closing = false;

  async function getJSON(url) {
    try {
      const r = await fetch(url, { cache: 'no-store' });
      return r.ok ? await r.json() : null;
    } catch (e) { return null; }
  }
  async function post(action) {
    try {
      const r = await fetch('/api/overview', { method: 'POST', headers: { 'X-RD-Request': '1', 'Content-Type': 'application/json' }, body: JSON.stringify({ action }) });
      return r.ok ? await r.json() : null;
    } catch (e) { return null; }
  }
  const status = () => getJSON('/api/overview');
  const activeWindow = () => getJSON('/api/window');

  // Kept in the page so an old test can find the id, but never shown. It sat on top of the
  // workspace strip (12/2, his screenshot). Close from the menu or the four-finger swipe.
  const pill = document.createElement('button');
  pill.type = 'button'; pill.id = 'rd-ov-close'; pill.hidden = true;
  pill.setAttribute('aria-label', 'Close Show all windows');
  pill.innerHTML = '<span>Show all windows</span><b aria-hidden="true">✕</b>';
  document.body.append(pill);
  function setOpen(open) {
    pill.hidden = true;
    rd.emit('overview', { open });
  }

  rd.overviewAvailable = async () => {
    if (available === null) {
      const s = await status();
      if (s) available = !!s.available;
      else return false;               // not answered: ask again next time
    }
    return available;
  };
  rd.overviewOpen = () => busy;

  rd.showAllWindows = async () => {
    if (busy) {                                          // tapped again while it is up: close it
      if (!closing) { closing = true; await post('close'); }
      return;
    }
    if (!rd.connected()) { rd.toast('Not connected'); return; }
    if (!(await rd.overviewAvailable())) { rd.toast('Show all windows isn’t available on this desktop'); return; }
    busy = true; closing = false;
    const before = await activeWindow();
    const prev = rd.getView ? rd.getView() : null;
    try {
      if (rd.view.zoom > 1.01) rd.setZoom(1);           // the whole desktop: every window in reach
      const res = await post('open');
      if (!res || !res.open) { rd.toast('Couldn’t open Show all windows'); if (prev) rd.restoreView(prev); return; }
      setOpen(true);
      // the bridge answers once it is up; wait until it closes: a window was picked, the backdrop
      // tapped, or closed from here (2 minutes at most)
      const t0 = Date.now();
      let st = { open: true };
      while (Date.now() - t0 < 120000) {
        await sleep(350);
        st = await status();
        if (!st || !st.open || !rd.connected()) break;
      }
      if (!st || st.open) return;                        // still up or no answer: leave the view as it is
      const after = await activeWindow();
      if (after && after.address && (!before || after.address !== before.address)) rd.frameRect(after);
      else if (prev) rd.restoreView(prev);
    } finally {
      busy = false; closing = false;
      setOpen(false);
    }
  };

  rd.on('request-overview', () => rd.showAllWindows());
  rd.on('connect', () => { if (available === null) rd.overviewAvailable().then((ok) => rd.emit('overview-available', { ok })); });
}
