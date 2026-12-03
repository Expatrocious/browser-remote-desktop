// The desktop's cursor shape (12/2, his ask: the resize arrows over a window's edge, the text bar
// and the rest, as on the PC). wayvnc sends no usable shapes (Hyprland shares named cursors as a
// blank image), so the bridge works the shape out itself and sends the theme's image over
// /api/cursor when it changes. The pointer the phone draws in trackpad mode takes it, and so does a
// mouse's pointer (a style rule on the input layer). Until a shape arrives the built-in arrow stays.
export function init(rd) {
  const el = document.getElementById('rd-cursor');
  if (!el) return;
  const DISPLAY = 24;                          // CSS px for one nominal cursor size (the arrow was 22)
  const style = document.createElement('style');
  document.head.append(style);
  const images = {};                           // shape id -> PNG data URL (sent once per connection)
  let ws = null, retries = 0, timer = null, shape = null;
  rd.cursorHot = { x: 2, y: 1.5 };             // the built-in arrow's tip

  function apply(msg) {
    if (msg.png) images[msg.id] = msg.png;
    const png = images[msg.id];
    if (!png || !msg.nominal) return;
    shape = msg;
    const f = DISPLAY / msg.nominal;
    const img = new Image();
    img.alt = '';
    img.width = Math.round(msg.w * f);
    img.height = Math.round(msg.h * f);
    img.src = png;
    el.replaceChildren(img);
    el.classList.add('shaped');
    rd.cursorHot = { x: msg.hx * f, y: msg.hy * f };
    if (rd.renderCursor) rd.renderCursor();
    mousePointer(img, msg, f);
  }

  // a mouse's pointer: the same image at the nominal size, and twice that on sharp screens
  function mousePointer(img, msg, f) {
    const draw = (k) => {
      const c = document.createElement('canvas');
      c.width = Math.max(1, Math.round(msg.w * f * k));
      c.height = Math.max(1, Math.round(msg.h * f * k));
      const g = c.getContext('2d');
      g.imageSmoothingQuality = 'high';
      g.drawImage(img, 0, 0, c.width, c.height);
      return c.toDataURL('image/png');
    };
    const ready = img.decode ? img.decode() : Promise.resolve();
    ready.then(() => {
      if (shape !== msg) return;
      const one = draw(1), two = draw(2);
      const hx = Math.round(msg.hx * f), hy = Math.round(msg.hy * f);
      style.textContent = `#rd-layer.mouse { cursor: url(${one}) ${hx} ${hy}, default !important;` +
        ` cursor: image-set(url(${one}) 1x, url(${two}) 2x) ${hx} ${hy}, default !important; }`;
    }).catch(() => {});
  }

  function connect() {
    clearTimeout(timer);
    if (ws || document.hidden || !rd.connected()) return;
    const sock = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/cursor`);
    ws = sock;
    sock.onopen = () => { retries = 0; };
    sock.onmessage = (e) => {
      if (sock !== ws || typeof e.data !== 'string') return;
      try { const m = JSON.parse(e.data); if (m && m.id) apply(m); } catch (err) {}
    };
    sock.onclose = () => {
      if (sock !== ws) return;
      ws = null;
      if (!document.hidden && rd.connected()) timer = setTimeout(connect, Math.min(15000, 1000 * 2 ** retries++));
    };
  }
  function close() {
    clearTimeout(timer);
    if (ws) { const s = ws; ws = null; try { s.close(); } catch (e) {} }
  }

  rd.on('connect', connect);
  rd.on('disconnect', close);
  // nothing to show while the page is away: the bridge stops watching when nobody listens
  document.addEventListener('visibilitychange', () => { if (document.hidden) close(); else connect(); });
  rd.cursorShape = () => shape;
  connect();
}
