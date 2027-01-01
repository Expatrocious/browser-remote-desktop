import { $, Bell, clamp, now } from './util.js';

// The picture on the glass: which part of the desktop, how large, and drawn pixel by pixel for this very display.

const VERTEX = `#version 300 es
uniform vec4 part; out vec2 at;
void main() { vec2 p = vec2(gl_VertexID & 1, gl_VertexID >> 1); at = part.xy + vec2(p.x, 1. - p.y) * part.zw; gl_Position = vec4(p * 2. - 1., 0, 1); }`;
const FRAGMENT = `#version 300 es
precision highp float; precision highp sampler2D;
uniform sampler2D film; uniform vec2 size; uniform vec2 step_; in vec2 at; out vec4 colour;
void main() {
  if (at.x < 0. || at.y < 0. || at.x > 1. || at.y > 1.) { colour = vec4(0); return; }
  colour = vec4(texture(film, at).rgb, 1.);
}`;

export class Screen extends Bell {
  constructor() {
    super();
    this.stage = $('#stage');
    this.canvas = $('#film');
    this.size = { w: 0, h: 0 };          // of the desktop, in its pixels
    this.view = { x: 0, y: 0, scale: 0 };  // the desktop's point in the stage's corner, and css pixels for one of its pixels
    this.box = { w: 0, h: 0 };
    this.frame = null;
    this.gl = null;
    new ResizeObserver(() => this.resized()).observe(this.stage);
    this.canvas.addEventListener('webglcontextlost', (e) => { e.preventDefault(); this.gl = null; });
    this.canvas.addEventListener('webglcontextrestored', () => this.draw());
    this.resized();
  }

  resized() {
    const r = this.stage.getBoundingClientRect();
    this.box = { w: r.width, h: r.height, l: r.left, t: r.top };
    this.dots = window.devicePixelRatio || 1;
    this.ring('box');
    this.draw();
  }

  film(about) {
    const was = this.size;
    this.size = { w: about.w, h: about.h };
    this.about = about;
    if (was.w !== about.w || was.h !== about.h) this.ring('size');
  }

  show(frame, about) {
    this.frame?.close();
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
    for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
    this.at = { part: gl.getUniformLocation(p, 'part'), size: gl.getUniformLocation(p, 'size'), step: gl.getUniformLocation(p, 'step_') };
    this.fresh = true;
    return gl;
  }

  paint() {
    if (!this.frame || !this.size.w || !this.box.w) return;
    const gl = this.gl ||= this.begin();
    if (!gl) return;
    const w = Math.round(this.box.w * this.dots), h = Math.round(this.box.h * this.dots);
    if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; }
    gl.viewport(0, 0, w, h);
    if (this.fresh) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, this.frame);
      this.fresh = false;
    }
    const { x, y, scale } = this.view, { w: W, h: H } = this.size;
    gl.uniform4f(this.at.part, x / W, y / H, this.box.w / scale / W, this.box.h / scale / H);
    gl.uniform2f(this.at.size, W, H);
    gl.uniform2f(this.at.step, 1 / (scale * this.dots) / W, 1 / (scale * this.dots) / H);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    const p = this.newest;
    if (p && !p.shown) { p.shown = now(); this.ring('shown', p); }
  }

  // The scale at which the whole desktop is to be seen.
  get fit() { return this.size.w ? Math.min(this.box.w / this.size.w, this.box.h / this.size.h) : 1; }
  get zoom() { return this.view.scale / this.fit; }

  // Shows this part; never more than the edges of the desktop, in the middle where it is smaller than the stage.
  look(x, y, scale) {
    const { w: W, h: H } = this.size, vw = this.box.w / scale, vh = this.box.h / scale;
    this.view = { x: vw >= W ? (W - vw) / 2 : clamp(x, 0, W - vw), y: vh >= H ? (H - vh) / 2 : clamp(y, 0, H - vh), scale };
    this.ring('view', this.view);
    this.draw();
  }

  toDesk(cx, cy) { return [this.view.x + (cx - this.box.l) / this.view.scale, this.view.y + (cy - this.box.t) / this.view.scale]; }
  toStage(x, y) { return [(x - this.view.x) * this.view.scale, (y - this.view.y) * this.view.scale]; }
}
