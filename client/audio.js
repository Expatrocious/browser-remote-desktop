// Desktop sound, like Chrome Remote Desktop's audio. The PC's speaker output is streamed
// over /api/audio as Opus (decoded with WebCodecs, Safari 26+/Chrome) or raw PCM, and
// played through a small jitter-buffered AudioWorklet (~120 ms behind the desktop).
// Browsers only allow sound to start from a tap/click/key, so "Sound on" waits for one.
export function init(rd) {
  const slot = rd.ui && rd.ui.slot('sound');
  let ctx = null, node = null, gain = null, ws = null, decoder = null, codec = null;
  let running = false, starting = false, retryTimer = null, retries = 0, ts = 0, leftover = null;
  let stats = { bufferedMs: 0, underruns: 0, droppedMs: 0 };

  const wanted = () => rd.settings.get('sound', false);

  // ---------- UI ----------
  let toggle, volume, statusEl;
  if (slot) {
    toggle = document.createElement('input');
    toggle.type = 'checkbox'; toggle.setAttribute('role', 'switch');
    toggle.checked = wanted();
    toggle.addEventListener('change', () => {
      rd.settings.set('sound', toggle.checked);
      if (toggle.checked) start(); else stop();
    });
    volume = document.createElement('input');
    volume.type = 'range'; volume.min = '0'; volume.max = '1'; volume.step = '0.05';
    volume.value = String(rd.settings.get('volume', 1));
    volume.className = 'rd-range';
    volume.setAttribute('aria-label', 'Volume');
    volume.addEventListener('input', () => { rd.settings.set('volume', +volume.value); if (gain) gain.gain.value = +volume.value; });
    statusEl = document.createElement('small');
    statusEl.className = 'rd-hint';
    slot.append(
      rd.ui.row('Play desktop sound', rd.ui.switchFor(toggle), 'Hear the PC on this device (about 0.1 s behind)'),
      rd.ui.row('Volume', volume),
      statusEl,
    );
  }
  function status(text) { if (statusEl) statusEl.textContent = text; }
  function syncToggle() { if (toggle) toggle.checked = wanted(); }

  // ---------- playback ----------
  async function start() {
    if (running || starting) return;
    starting = true;
    try {
      try { if (navigator.audioSession) navigator.audioSession.type = 'playback'; } catch (e) {}   // iPhone: ignore the silent switch
      if (!ctx) {
        const AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) { status('This browser cannot play sound.'); return; }
        try { ctx = new AC({ sampleRate: 48000, latencyHint: 'interactive' }); }
        catch (e) { ctx = new AC({ latencyHint: 'interactive' }); }
        await ctx.audioWorklet.addModule('/rd/audio-worklet.js');
        node = new AudioWorkletNode(ctx, 'rd-player', { numberOfInputs: 0, outputChannelCount: [2], processorOptions: { inRate: 48000, targetMs: 120, maxMs: 400 } });
        node.port.onmessage = (e) => { if (e.data && e.data.type === 'stats') { stats = e.data; rd.audioStats = stats; } };
        gain = ctx.createGain();
        gain.gain.value = +rd.settings.get('volume', 1);
        node.connect(gain).connect(ctx.destination);
      }
      await ctx.resume();
      if (ctx.state !== 'running') { status('Tap anywhere on the desktop to start the sound.'); armUnlock(); return; }
      codec = await pickCodec();
      connect();
      running = true;
      status(`Playing (${codec === 'opus' ? 'Opus' : 'uncompressed'})`);
    } catch (e) {
      status('Sound could not start: ' + (e && e.message ? e.message : e));
    } finally {
      starting = false;
    }
  }

  async function pickCodec() {
    try {
      if (window.AudioDecoder && window.EncodedAudioChunk) {
        const r = await AudioDecoder.isConfigSupported({ codec: 'opus', sampleRate: 48000, numberOfChannels: 2 });
        if (r && r.supported) return 'opus';
      }
    } catch (e) {}
    return 'pcm';
  }

  function makeDecoder() {
    decoder = new AudioDecoder({
      output: (data) => {
        try {
          const n = data.numberOfFrames;
          const l = new Float32Array(n), r = new Float32Array(n);
          data.copyTo(l, { planeIndex: 0, format: 'f32-planar' });
          if (data.numberOfChannels > 1) data.copyTo(r, { planeIndex: 1, format: 'f32-planar' }); else r.set(l);
          node.port.postMessage({ l, r }, [l.buffer, r.buffer]);
        } finally { data.close(); }
      },
      error: () => { codec = 'pcm'; reconnect(); },          // fall back to uncompressed audio
    });
    decoder.configure({ codec: 'opus', sampleRate: 48000, numberOfChannels: 2 });
    ts = 0;
  }

  function pushPcm(buf) {
    let bytes = new Uint8Array(buf);
    if (leftover) { const m = new Uint8Array(leftover.length + bytes.length); m.set(leftover); m.set(bytes, leftover.length); bytes = m; leftover = null; }
    const usable = bytes.length - (bytes.length % 4);
    if (usable < bytes.length) leftover = bytes.slice(usable);
    const s16 = new Int16Array(bytes.buffer, bytes.byteOffset, usable / 2);
    const n = s16.length / 2, l = new Float32Array(n), r = new Float32Array(n);
    for (let i = 0; i < n; i++) { l[i] = s16[2 * i] / 32768; r[i] = s16[2 * i + 1] / 32768; }
    node.port.postMessage({ l, r }, [l.buffer, r.buffer]);
  }

  function connect() {
    clearTimeout(retryTimer);
    if (ws) { try { ws.close(); } catch (e) {} }
    if (decoder) { try { decoder.close(); } catch (e) {} decoder = null; }
    leftover = null;
    if (node) node.port.postMessage({ type: 'reset' });
    if (codec === 'opus') makeDecoder();
    const sock = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/audio?codec=${codec}`);
    sock.binaryType = 'arraybuffer';
    ws = sock;
    sock.onopen = () => { retries = 0; };
    sock.onmessage = (e) => {
      if (sock !== ws) return;
      if (typeof e.data === 'string') return;          // stream header
      if (codec === 'opus') {
        if (!decoder || decoder.state !== 'configured') return;
        if (decoder.decodeQueueSize > 25) return;        // decoder falling behind: skip, never pile up delay
        decoder.decode(new EncodedAudioChunk({ type: 'key', timestamp: ts, duration: 20000, data: e.data }));
        ts += 20000;
      } else {
        pushPcm(e.data);
      }
    };
    sock.onclose = () => { if (sock === ws && running) reconnect(); };
  }

  function reconnect() {
    clearTimeout(retryTimer);
    if (!running && !wanted()) return;
    const delay = Math.min(10000, 800 * Math.pow(2, retries++));
    status('Reconnecting sound…');
    retryTimer = setTimeout(() => { if (running) { connect(); status(`Playing (${codec === 'opus' ? 'Opus' : 'uncompressed'})`); } }, delay);
  }

  function stop() {
    running = false;
    clearTimeout(retryTimer);
    if (ws) { try { ws.close(); } catch (e) {} ws = null; }
    if (decoder) { try { decoder.close(); } catch (e) {} decoder = null; }
    if (ctx) { try { ctx.suspend(); } catch (e) {} }
    status('Off');
  }

  // a tap / click / key unlocks audio when the setting is on but the browser blocked autoplay
  let unlockArmed = false;
  function armUnlock() {
    if (unlockArmed) return;
    unlockArmed = true;
    const handler = () => {
      if (!wanted()) { cleanup(); return; }
      if (running) { if (ctx && ctx.state !== 'running') ctx.resume(); cleanup(); return; }
      start().then(() => { if (running) cleanup(); });
    };
    const cleanup = () => {
      unlockArmed = false;
      for (const t of ['touchend', 'pointerup', 'keydown']) document.removeEventListener(t, handler, true);
    };
    for (const t of ['touchend', 'pointerup', 'keydown']) document.addEventListener(t, handler, true);
  }

  rd.audio = { start, stop, get running() { return running; }, get codec() { return codec; } };

  rd.on('connect', () => {
    syncToggle();
    if (wanted() && !running) {
      armUnlock();
      status('Sound is on: tap anywhere to start it.');
    }
  });
  rd.on('disconnect', () => { if (running) stop(); if (wanted()) status('Sound resumes when you reconnect.'); });
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && running && ctx && ctx.state !== 'running') { ctx.resume().catch(() => armUnlock()); }
  });
  if (!slot) return;
  status(wanted() ? 'Sound is on: tap anywhere to start it.' : 'Off');
}
