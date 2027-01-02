import { $, Bell, CALM, clamp, now } from './util.js';

// The picture on the glass: which part of the desktop, how large, and drawn pixel by pixel for this very display.

const VERTEX = `#version 300 es
uniform vec4 part; out vec2 at;
void main() { vec2 p = vec2(gl_VertexID & 1, gl_VertexID >> 1); at = part.xy + vec2(p.x, 1. - p.y) * part.zw; gl_Position = vec4(p * 2. - 1., 0, 1); }`;
// Catmull-Rom: sharp, and without steps. When the picture is made smaller the curve gets as much wider, so every pixel
// of the desktop counts and no stroke of a letter falls out. Two neighbours are read at once, 16 looks are enough.
const FRAGMENT = `#version 300 es
precision highp float; precision highp sampler2D;
uniform sampler2D film; uniform vec2 size; uniform vec2 per; uniform float level; uniform float plain;
in vec2 at; out vec4 colour;
float w(float x) { x = abs(x); return x < 1. ? (1.5 * x - 2.5) * x * x + 1. : x < 2. ? ((2.5 - .5 * x) * x - 4.) * x + 2. : 0.; }
void main() {
  if (at.x < 0. || at.y < 0. || at.x > 1. || at.y > 1.) { colour = vec4(0); return; }
  vec2 p = at * size;
  if (plain > 0.) { colour = vec4(texelFetch(film, ivec2(clamp(p, vec2(0), size - 1.)), 0).rgb, 1.); return; }
  vec2 wide = max(per, vec2(1)), first = floor(p - .5) - 3.;
  vec4 wx, wy, px, py;
  for (int i = 0; i < 4; i++) {
    vec2 a = first + float(2 * i) + .5, wa = vec2(w((a.x - p.x) / wide.x), w((a.y - p.y) / wide.y)), wb = vec2(w((a.x + 1. - p.x) / wide.x), w((a.y + 1. - p.y) / wide.y));
    vec2 s = wa + wb, t = a + clamp(wb / mix(s, vec2(1), vec2(lessThan(abs(s), vec2(1e-5)))), 0., 1.);
    wx[i] = s.x; wy[i] = s.y; px[i] = t.x / size.x; py[i] = t.y / size.y;
  }
  vec3 sum = vec3(0); float all = 0.;
  for (int y = 0; y < 4; y++) {
    if (wy[y] == 0.) continue;
    for (int x = 0; x < 4; x++) { float k = wx[x] * wy[y]; if (k == 0.) continue; sum += k * textureLod(film, vec2(px[x], py[y]), level).rgb; all += k; }
  }
  colour = vec4(clamp(sum / all, 0., 1.), 1.);
}`;

export class Screen extends Bell {
  constructor() {
    super();
    this.stage = $('#stage');
    this.canvas = $('#film');
    this.size = { w: 0, h: 0 };            // of the desktop, in its pixels
    this.dense = 1;                        // so many of them for one of its units
    this.view = { x: 0, y: 0, scale: 1 };  // the desktop's point in the stage's corner, and css pixels for one of its pixels
    this.box = { w: 0, h: 0, l: 0, t: 0 };
    this.low = 0;                          // so much at the bottom is covered by the phone's keyboard
    this.frame = null;
    this.gl = null;
    this.crisp = false;
    new ResizeObserver(() => this.resized()).observe(this.stage);
    visualViewport?.addEventListener('resize', () => this.resized());
    this.canvas.addEventListener('webglcontextlost', (e) => { e.preventDefault(); this.gl = null; });
    this.canvas.addEventListener('webglcontextrestored', () => this.draw());
    this.resized();
  }

  resized() {
    const r = this.stage.getBoundingClientRect(), was = this.box;
    if (!r.width) return;
    // ("Request Desktop Website" on an iPhone shows the page smaller than it is: then fewer dots are enough)
    this.dots = Math.min(3, (devicePixelRatio || 1) * Math.min(1, visualViewport?.scale || 1));
    if (r.width === was.w && r.height === was.h) { this.draw(); return; }
    const fitted = !was.w || this.zoom < 1.01, { x, y, scale } = this.view;
    this.box = { w: r.width, h: r.height, l: r.left, t: r.top };
    if (this.size.w) {
      // turned around, the same place stays in the middle
      if (fitted) this.look(0, 0, this.fit);
      else this.look(x + was.w / 2 / scale - r.width / 2 / scale, y + was.h / 2 / scale - r.height / 2 / scale, scale);
    }
    this.ring('box');
    this.draw();
  }

  // So much at the bottom can't be seen: the desktop may be pushed up as far.
  cover(px) {
    if (px === this.low) return;
    this.low = px;
    this.look(this.view.x, this.view.y, this.view.scale);
    this.ring('cover', px);
  }

  film(about) {
    const was = this.size;
    this.size = { w: about.w, h: about.h };
    this.dense = about.scale || 1;
    this.about = about;
    if (was.w === about.w && was.h === about.h) return;
    // another monitor, or the first one
    this.look(0, 0, this.fit);
    this.ring('size');
  }

  show(frame, about) {
    if (this.frame !== frame) this.frame?.close?.();
    this.frame = frame;
    this.newest = about;
    this.fresh = true;
    this.draw();
  }

  // At the next refresh of the display, once, however much changes until then.
  draw() {
    if (this.due) return;
    this.due = requestAnimationFrame(() => { this.due = 0; this.paint(); });
  }

  begin() {
    const gl = this.canvas.getContext('webgl2', { alpha: true, antialias: false, depth: false, stencil: false, powerPreference: 'high-performance', premultipliedAlpha: true });
    if (!gl) return null;
    const p = gl.createProgram();
    for (const [kind, text] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
      const s = gl.createShader(kind);
      gl.shaderSource(s, text);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(gl.getShaderInfoLog(s));
      gl.attachShader(p, s);
    }
    gl.linkProgram(p);
    gl.useProgram(p);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_NEAREST], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE],
      [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE], [gl.TEXTURE_MAX_LEVEL, 0]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
    this.at = Object.fromEntries(['part', 'size', 'per', 'level', 'plain'].map((n) => [n, gl.getUniformLocation(p, n)]));
    this.levels = 0;
    this.fresh = true;
    return gl;
  }

  paint() {
    const { w: W, h: H } = this.size, began = now();
    if (!this.frame || !W || !this.box.w) return;
    const w = Math.round(this.box.w * this.dots), h = Math.round(this.box.h * this.dots), { x, y, scale } = this.view;
    if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; }
    const gl = this.flat ? null : (this.gl ||= this.begin());
    if (!gl) this.paintFlat(w, h);
    else {
      gl.viewport(0, 0, w, h);
      // (more than twice as small: from a picture that is half as large, which the chip makes)
      const per = 1 / (scale * this.dots), level = clamp(Math.floor(Math.log2(per)), 0, 3);
      if (this.fresh) {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, this.frame);
        this.levels = 0;
      }
      if (level > this.levels) {
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAX_LEVEL, level);
        gl.generateMipmap(gl.TEXTURE_2D);
        this.levels = level;
      }
      const part = 2 ** level;
      gl.uniform4f(this.at.part, x / W, y / H, this.box.w / scale / W, this.box.h / scale / H);
      gl.uniform2f(this.at.size, W / part, H / part);
      gl.uniform2f(this.at.per, per / part, per / part);
      gl.uniform1f(this.at.level, level);
      gl.uniform1f(this.at.plain, this.crisp && per < 1 ? 1 : 0);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
    if (this.fresh) this.ms = (this.ms ?? now() - began) * 0.95 + (now() - began) * 0.05;
    this.fresh = false;
    const p = this.newest;
    if (p && !p.shown) { p.shown = now(); this.ring('shown', p); }
  }

  // Without WebGL.
  paintFlat(w, h) {
    this.flat ||= this.canvas.getContext('2d');
    const g = this.flat, { x, y, scale } = this.view, k = scale * this.dots;
    if (!g) return;
    g.clearRect(0, 0, w, h);
    g.imageSmoothingEnabled = !(this.crisp && k > 1);
    g.imageSmoothingQuality = 'high';
    g.drawImage(this.frame, -x * k, -y * k, this.size.w * k, this.size.h * k);
  }

  // The scale at which the whole desktop is to be seen.
  get fit() { return this.size.w ? Math.min(this.box.w / this.size.w, this.box.h / this.size.h) : 1; }
  get zoom() { return this.view.scale / this.fit; }
  // ... and where it is going, while it glides
  get aim() { return (this.goal ?? this.view.scale) / this.fit; }
  // Things are as large as on the desk.
  get actual() { return 1 / this.dense / this.fit; }
  get most() { return clamp(this.actual * 1.5, 4, 16); }

  // Shows this part; never more than the edges of the desktop, in the middle where it is smaller than the stage.
  look(x, y, scale) {
    if (!this.size.w) return;
    scale = clamp(scale, this.fit, this.fit * this.most);
    const { w: W, h: H } = this.size, vw = this.box.w / scale, vh = this.box.h / scale, free = (this.box.h - this.low) / scale;
    const was = this.view, top = vh >= H ? (H - vh) / 2 : 0;
    this.view = {
      x: vw >= W - 0.5 ? (W - vw) / 2 : clamp(x, 0, W - vw),
      // (where the keyboard covers something, what lies below it can be pushed up)
      y: free >= H - 0.5 ? (H - vh) / 2 : clamp(y, Math.min(top, 0), Math.max(top, H - free)),
      scale,
    };
    if (was.x !== this.view.x || was.y !== this.view.y || was.scale !== scale) { this.ring('view', this.view); this.draw(); }
  }

  // The desktop's point `at` comes to lie at this place of the stage.
  pin(at, [cx, cy], scale = this.view.scale) {
    scale = clamp(scale, this.fit, this.fit * this.most);
    this.look(at[0] - (cx - this.box.l) / scale, at[1] - (cy - this.box.t) / scale, scale);
  }

  // Glides there, unless less movement is wanted.
  glide(x, y, scale) {
    this.halt();
    if (!this.size.w) return;
    const from = this.view;
    this.look(x, y, scale);
    const to = this.view;
    if (CALM.matches) return;
    this.goal = to.scale;
    const t0 = now(), ms = 200, middle = (v) => [v.x + this.box.w / 2 / v.scale, v.y + this.box.h / 2 / v.scale], a = middle(from), b = middle(to);
    const step = () => {
      const t = Math.min(1, (now() - t0) / ms), k = 1 - (1 - t) ** 3;
      if (t >= 1) { this.goal = null; this.look(to.x, to.y, to.scale); return; }
      const s = from.scale * (to.scale / from.scale) ** k;
      // (the place moves with what can be seen of it, so it all seems to come from one point)
      const q = Math.abs(to.scale - from.scale) < 1e-9 ? k : (1 / from.scale - 1 / s) / (1 / from.scale - 1 / to.scale);
      this.view = { x: a[0] + (b[0] - a[0]) * q - this.box.w / 2 / s, y: a[1] + (b[1] - a[1]) * q - this.box.h / 2 / s, scale: s };
      this.ring('view', this.view);
      this.draw();
      this.gliding = requestAnimationFrame(step);
    };
    step();
  }

  halt() { cancelAnimationFrame(this.gliding); this.goal = null; }

  // Zooms to so many times the whole desktop, around a place of the stage.
  zoomTo(zoom, [cx, cy] = this.middle, glide = true) {
    const scale = clamp(zoom, 1, this.most) * this.fit, p = this.toDesk(cx, cy);
    const x = p[0] - (cx - this.box.l) / scale, y = p[1] - (cy - this.box.t) / scale;
    if (glide) this.glide(x, y, scale);
    else { this.halt(); this.look(x, y, scale); }
  }

  // Fills the glass with this part of the desktop (of 1 in each direction).
  frameOn({ x, y, w, h }) {
    const { w: W, h: H } = this.size, scale = clamp(Math.min(this.box.w / (w * W), this.box.h / (h * H)) * 0.97, this.fit, this.fit * this.most);
    this.glide((x + w / 2) * W - this.box.w / 2 / scale, (y + h / 2) * H - this.box.h / 2 / scale, scale);
  }

  // Moves just so far that this point (in the desktop's pixels) can be seen well.
  reveal([x, y], m = 56) {
    const v = this.view, w = this.box.w, h = this.box.h - this.low;
    const mx = Math.min(m, w / 3), my = Math.min(m, h / 3), sx = (x - v.x) * v.scale, sy = (y - v.y) * v.scale;
    const dx = sx < mx ? sx - mx : sx > w - mx ? sx - (w - mx) : 0, dy = sy < my ? sy - my : sy > h - my ? sy - (h - my) : 0;
    if (dx || dy) this.look(v.x + dx / v.scale, v.y + dy / v.scale, v.scale);
  }

  get middle() { return [this.box.l + this.box.w / 2, this.box.t + (this.box.h - this.low) / 2]; }
  toDesk(cx, cy) { return [this.view.x + (cx - this.box.l) / this.view.scale, this.view.y + (cy - this.box.t) / this.view.scale]; }
  // a place of the glass as a place of the desktop, of 1 in each direction
  toPart(cx, cy) { const p = this.toDesk(cx, cy); return [clamp(p[0] / this.size.w, 0, 1), clamp(p[1] / this.size.h, 0, 1)]; }
  toGlass(px, py) { return [this.box.l + (px * this.size.w - this.view.x) * this.view.scale, this.box.t + (py * this.size.h - this.view.y) * this.view.scale]; }
}
