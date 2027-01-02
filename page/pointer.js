import { $, make, now } from './util.js';

// The desktop's pointer as it looks there. For fingers it is drawn here, so it follows them at once, however far away the
// desktop is; a mouse gets it from the browser.

const ARROW = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 22 22" width="66" height="66"><path d="M2 1.5 L2 17.5 L6.3 13.6 L9.2 20.3 L12.3 19 L9.4 12.4 L15.2 12.4 Z" fill="#111" stroke="#fff" stroke-width="1.4" stroke-linejoin="round"/></svg>');
// The usual size of a pointer here, in css pixels.
const USUAL_SIZE = 24;

export class Pointer {
  constructor(rd) {
    this.rd = rd;
    this.box = $('#pointer');
    this.shapes = new Map();
    this.touched = -1e9;
    this.style = document.head.appendChild(make('style'));
    this.wear({ id: -1, src: ARROW, w: 22, h: 22, hx: 2, hy: 1.5, nominal: 22 });
    rd.link.on('fresh', () => this.shapes.clear());
    rd.link.on('shape', (v) => this.hear(v));
    // Somebody else moved it, or a program did. (What this hand did a moment ago counts more: then it is looked at once it
    // rests, and forgotten should it have moved on by then.)
    rd.link.on('pointer', (x, y, there) => {
      clearTimeout(this.told);
      if (!there) return;
      const mine = this.touched, take = () => { if (this.touched === mine) { rd.send.at = [x, y]; this.place(); } };
      const wait = 200 - (now() - mine);
      if (wait > 0) this.told = setTimeout(take, wait); else take();
    });
    rd.link.on('state', () => this.place());
    rd.on('mouse', () => this.place());
    rd.screen.on('view', () => this.place());
    rd.screen.on('size', () => this.place());
  }

  hear(v) {
    const id = v.getUint32(1, true), w = v.getUint16(5, true), h = v.getUint16(7, true);
    if (!w) { this.hidden = true; this.place(); return; }
    let s = this.shapes.get(id);
    if (v.byteLength > 15) {
      const png = new Uint8Array(v.buffer, v.byteOffset + 15, v.byteLength - 15);
      let text = '';
      for (let i = 0; i < png.length; i += 4096) text += String.fromCharCode(...png.subarray(i, i + 4096));
      s = { id, w, h, hx: v.getInt16(9, true), hy: v.getInt16(11, true), nominal: v.getUint16(13, true) & 0x7fff || 24,
        text: !!(v.getUint16(13, true) & 0x8000), src: 'data:image/png;base64,' + btoa(text) };
      this.shapes.set(id, s);
    }
    this.hidden = false;
    if (s) this.wear(s);
  }

  wear(s) {
    this.now = s;
    const k = USUAL_SIZE / s.nominal, img = new Image();
    img.src = s.src;
    img.width = Math.round(s.w * k);
    img.height = Math.round(s.h * k);
    img.alt = '';
    this.hot = [s.hx * k, s.hy * k];
    // (the old one stays until the new one can be shown)
    img.decode().catch(() => {}).then(() => {
      if (this.now !== s) return;
      this.box.replaceChildren(img);
      this.place();
      this.forMouse(img, s, k);
    });
  }

  // A mouse's pointer: the same picture, at the size a pointer has here, and twice as fine for sharp displays.
  forMouse(img, s, k) {
    if (!s.rule) {
      const draw = (f) => {
        const c = make('canvas', { width: Math.max(1, Math.round(s.w * k * f)), height: Math.max(1, Math.round(s.h * k * f)) }), g = c.getContext('2d');
        g.imageSmoothingQuality = 'high';
        g.drawImage(img, 0, 0, c.width, c.height);
        return c.toDataURL();
      };
      const spot = `${Math.round(s.hx * k)} ${Math.round(s.hy * k)}`, one = draw(1);
      s.rule = `#stage.mouse{cursor:url(${one}) ${spot},default;cursor:image-set(url(${one}) 1x,url(${draw(2)}) 2x) ${spot},default}`;
    }
    this.style.textContent = s.rule;
  }

  // (a desktop that hides its pointer while you type shows it again at the next movement)
  woken() {
    this.touched = now();
    if (this.hidden) { this.hidden = false; this.place(); }
  }

  get seen() { return this.rd.settings.get('mode') !== 'touch' && !this.rd.byMouse && this.rd.link.up && this.rd.screen.size.w > 0; }

  place() {
    const { screen, send } = this.rd;
    const on = this.seen;
    this.box.classList.toggle('on', on);
    this.box.classList.toggle('faint', !!this.hidden);
    screen.stage.classList.toggle('hides', !!this.hidden && !!this.rd.byMouse);
    if (!on) return;
    const [x, y] = screen.toGlass(...send.at), d = screen.dots;
    this.box.style.transform = `translate(${Math.round((x - this.hot[0]) * d) / d}px,${Math.round((y - this.hot[1]) * d) / d}px)`;
  }
}
