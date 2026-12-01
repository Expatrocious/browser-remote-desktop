// Jitter-buffered player for the desktop's sound. Receives planar Float32 stereo at
// 48 kHz from audio.js, resamples to the device rate, keeps ~120 ms buffered and
// nudges its speed to follow clock drift (no slow build-up of delay).
class RdPlayer extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const o = (options && options.processorOptions) || {};
    this.inRate = o.inRate || 48000;
    this.base = this.inRate / sampleRate;                 // input samples per output sample
    this.cap = this.inRate * 3;                           // 3 s ring
    this.L = new Float32Array(this.cap);
    this.R = new Float32Array(this.cap);
    this.r = 0; this.w = 0; this.size = 0; this.frac = 0;
    this.target = Math.round(this.inRate * (o.targetMs || 120) / 1000);
    this.max = Math.round(this.inRate * (o.maxMs || 400) / 1000);
    this.playing = false;
    this.underruns = 0; this.dropped = 0; this.tick = 0;
    this.port.onmessage = (e) => {
      const d = e.data;
      if (d && d.type === 'reset') { this.r = this.w = this.size = 0; this.frac = 0; this.playing = false; return; }
      if (d && d.type === 'target') { this.target = Math.round(this.inRate * d.ms / 1000); return; }
      if (!d || !d.l) return;
      const l = d.l, r = d.r || d.l, n = l.length;
      for (let i = 0; i < n; i++) {
        this.L[this.w] = l[i]; this.R[this.w] = r[i];
        this.w = (this.w + 1) % this.cap;
      }
      this.size += n;
      if (this.size > this.max) {                         // network burst: drop the oldest audio
        const drop = this.size - this.target;
        this.r = (this.r + drop) % this.cap; this.size -= drop; this.dropped += drop;
      }
    };
  }

  process(inputs, outputs) {
    const out = outputs[0];
    const ol = out[0], or = out[1] || out[0];
    const n = ol.length;
    if (!this.playing) {
      if (this.size >= this.target) this.playing = true;
      else { ol.fill(0); if (or !== ol) or.fill(0); return true; }
    }
    // drift control: speed up slightly when the buffer grows, slow down when it shrinks
    let step = this.base;
    if (this.size > this.target * 1.5) step *= 1.004;
    else if (this.size < this.target * 0.6) step *= 0.996;
    for (let i = 0; i < n; i++) {
      if (this.size < 2) {                                // underrun: wait for the buffer to refill
        this.playing = false; this.underruns++;
        for (let j = i; j < n; j++) { ol[j] = 0; or[j] = 0; }
        break;
      }
      const a = this.r, b = (this.r + 1) % this.cap, f = this.frac;
      ol[i] = this.L[a] + (this.L[b] - this.L[a]) * f;
      or[i] = this.R[a] + (this.R[b] - this.R[a]) * f;
      this.frac += step;
      while (this.frac >= 1 && this.size > 0) { this.frac -= 1; this.r = (this.r + 1) % this.cap; this.size--; }
    }
    if (++this.tick % 375 === 0) {                        // ~1 s at 128-frame quanta
      this.port.postMessage({ type: 'stats', bufferedMs: Math.round(this.size * 1000 / this.inRate), underruns: this.underruns, droppedMs: Math.round(this.dropped * 1000 / this.inRate) });
    }
    return true;
  }
}
registerProcessor('rd-player', RdPlayer);
