// Show all windows, Mac Mission Control style (12/1, user request).
//
// Opens the desktop's own overview (live thumbnails of every window; tap one to bring it to
// the front) through the bridge (/api/overview). While it is up, the phone shows the whole
// desktop so every window is in reach, and a tap goes straight to the window under the finger,
// also in trackpad mode. When a window is picked, the phone frames that window, ready to use;
// closed without picking one, the view goes back to where it was.
//
// Open it from the top of the session menu, or swipe up with four fingers (the gesture iPad uses
// for its app switcher). Hidden gestures need a visible way in, so the menu has it too.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function init(rd) {
  let available = null, busy = false;

  async function getJSON(url) {
    try {
      const r = await fetch(url, { cache: 'no-store' });
      return r.ok ? await r.json() : null;
    } catch (e) { return null; }
  }
  const status = () => getJSON('/api/overview');
  const activeWindow = () => getJSON('/api/window');

  rd.overviewAvailable = async () => {
    if (available === null) {
      const s = await status();
      if (s) available = !!s.available;
      else return false;               // not answered: ask again next time
    }
    return available;
  };

  rd.showAllWindows = async () => {
    if (!rd.connected()) { rd.toast('Not connected'); return; }
    if (busy) return;
    if (!(await rd.overviewAvailable())) { rd.toast('Show all windows isn’t available on this desktop'); return; }
    busy = true;
    const before = await activeWindow();
    const prev = rd.getView ? rd.getView() : null;
    try {
      if (rd.view.zoom > 1.01) rd.setZoom(1);           // the whole desktop: every window in reach
      let res = null;
      try {
        const r = await fetch('/api/overview', { method: 'POST', headers: { 'X-RD-Request': '1', 'Content-Type': 'application/json' }, body: '{"action":"open"}' });
        res = r.ok ? await r.json() : null;
      } catch (e) {}
      if (!res || !res.open) { rd.toast('Couldn’t open Show all windows'); if (prev) rd.restoreView(prev); return; }
      rd.directTap = true;
      // the bridge answers once it is up; wait until it closes: a window was picked or the
      // backdrop tapped (2 minutes at most)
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
      rd.directTap = false;
      busy = false;
    }
  };

  rd.on('request-overview', () => rd.showAllWindows());
  rd.on('connect', () => { if (available === null) rd.overviewAvailable().then((ok) => rd.emit('overview-available', { ok })); });
}
