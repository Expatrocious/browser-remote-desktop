// Desktop sound, like Chrome Remote Desktop's audio. The PC's speaker output is streamed
// over /api/audio as Opus (decoded with WebCodecs, Safari 26+/Chrome) or raw PCM, and
// played through a small jitter-buffered AudioWorklet (~120 ms behind the desktop).
// Browsers only allow sound to start from a tap/click/key, so "Sound on" waits for one.
//
// It also heals itself (12/2026: on an iPhone the sound stopped and stayed off until a reload):
// - Safari pauses a page's sound for other apps, calls, dictation and the app switcher, and its
//   resume() then waits for a tap without ever failing. So nothing waits on resume() for more
//   than 1.5 s, every tap resumes paused sound, and a toast says when a tap is needed.
// - A watchdog restarts the stream when no data arrives for 2.5 s (the PC sends packets even
//   during silence) or the decoder stops producing sound, and rebuilds the player (on the next
//   tap) when its audio clock stops.
// - When the remote desktop reconnects, the sound comes back by itself if the browser allows it.
// - The page tells the bridge what went wrong (one line in its log), so a failure can be traced.
export function init(rd) {
  const slot = rd.ui && rd.ui.slot('sound');
  let ctx = null, node = null, gain = null, ws = null, decoder = null, codec = null;
  let running = false, starting = false, retryTimer = null, retries = 0, ts = 0, leftover = null;
  let stats = { bufferedMs: 0, underruns: 0, droppedMs: 0 };
  let gen = 0, wsSince = 0, lastMsg = 0, lastFed = 0, clockAt = -1, clockMoved = 0;
  let heals = 0, healStreak = 0, lastHeal = '', tapNeeded = false, lastHint = -1e9, lastStartFail = -1e9;
  let pendingNote = null, notes = 0, stallTest = false;

  const wanted = () => rd.settings.get('sound', false);
  const now = () => performance.now();
  const connected = () => (typeof rd.connected === 'function' ? rd.connected() : true);
  const playingText = () => `Playing (${codec === 'opus' ? 'Opus' : 'uncompressed'})`;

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
    if (rd.ui.fillRange) rd.ui.fillRange(volume);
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
    const g = gen;
    const abandoned = () => {                            // turned off (or disconnected) while starting
      if (g === gen && wanted()) return false;
      if (ctx && !running && ctx.state === 'running') { try { ctx.suspend().catch(() => {}); } catch (e) {} }
      return true;
    };
    try {
      try { if (navigator.audioSession) navigator.audioSession.type = 'playback'; } catch (e) {}   // iPhone: ignore the silent switch
      if (ctx && (ctx.state === 'closed' || !node)) dropContext();
      if (!ctx) {
        const AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) { status('This browser cannot play sound.'); return; }
        try { ctx = new AC({ sampleRate: 48000, latencyHint: 'interactive' }); }
        catch (e) { ctx = new AC({ latencyHint: 'interactive' }); }
        ctx.onstatechange = onContextState;
        try { ctx.resume().catch(() => {}); } catch (e) {}   // still inside the tap: this is what unlocks sound on an iPhone
        await ctx.audioWorklet.addModule('/rd/audio-worklet.js');
        node = new AudioWorkletNode(ctx, 'rd-player', { numberOfInputs: 0, outputChannelCount: [2], processorOptions: { inRate: 48000, targetMs: 120, maxMs: 400 } });
        node.port.onmessage = (e) => { if (e.data && e.data.type === 'stats') { stats = e.data; rd.audioStats = stats; } };
        gain = ctx.createGain();
        gain.gain.value = +rd.settings.get('volume', 1);
        node.connect(gain).connect(ctx.destination);
      }
      if (abandoned()) return;
      if (!(await resumeContext(1500))) {
        if (!abandoned()) needTap('Tap anywhere on the desktop to start the sound.');
        return;
      }
      codec = await pickCodec();
      if (abandoned()) return;
      tapNeeded = false;
      connect();
      running = true;
      clockAt = -1; clockMoved = now();
      status(playingText());
    } catch (e) {
      lastStartFail = now();
      status('Sound could not start: ' + (e && e.message ? e.message : e));
    } finally {
      starting = false;
    }
  }

  // resume() can wait forever on an iPhone (until a tap), so it is never awaited without a limit
  function resumeContext(ms) {
    const c = ctx;
    if (!c) return Promise.resolve(false);
    if (c.state === 'running') return Promise.resolve(true);
    return new Promise((done) => {
      let timer = null;
      const finish = () => { clearTimeout(timer); done(c === ctx && c.state === 'running'); };
      timer = setTimeout(finish, ms);
      try { c.resume().then(finish, finish); } catch (e) { finish(); }
    });
  }

  function dropContext() {
    if (ctx) {
      ctx.onstatechange = null;
      if (ctx.state !== 'closed') { try { ctx.close().catch(() => {}); } catch (e) {} }
    }
    ctx = node = gain = null;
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
          lastFed = now();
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
    lastFed = now();
  }

  function connect() {
    clearTimeout(retryTimer);
    if (ws) { const old = ws; ws = null; try { old.close(); } catch (e) {} }
    if (decoder) { try { decoder.close(); } catch (e) {} decoder = null; }
    leftover = null; stallTest = false;
    if (node) node.port.postMessage({ type: 'reset' });
    if (codec === 'opus') makeDecoder();
    const sock = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/audio?codec=${codec}`);
    sock.binaryType = 'arraybuffer';
    ws = sock;
    wsSince = lastMsg = lastFed = now();
    sock.onopen = () => {
      if (sock !== ws) return;
      retries = 0;
      if (pendingNote) { const ev = pendingNote; pendingNote = null; note(ev); }
    };
    sock.onmessage = (e) => {
      if (sock !== ws || stallTest) return;
      lastMsg = now();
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
    retryTimer = setTimeout(() => { if (running) { connect(); status(playingText()); } }, delay);
  }

  function stop() {
    gen++;
    running = false;
    clearTimeout(retryTimer);
    if (ws) { const old = ws; ws = null; try { old.close(); } catch (e) {} }
    if (decoder) { try { decoder.close(); } catch (e) {} decoder = null; }
    if (ctx && ctx.state !== 'closed') { try { ctx.suspend().catch(() => {}); } catch (e) {} }
    status('Off');
  }

  // ---------- self-healing ----------
  // tells the bridge what went wrong on this side (one line in its log), to trace failures later
  function note(event) {
    if (notes >= 50) return;
    if (!ws || ws.readyState !== 1) { pendingNote = event; return; }
    notes++;
    try {
      ws.send(JSON.stringify({ event, ctx: ctx ? ctx.state : 'none', why: lastHeal, heals,
                               buf: stats.bufferedMs, under: stats.underruns, hidden: document.hidden }));
    } catch (e) {}
  }

  // the browser paused the sound and only a tap may restart it: say so where it can be seen
  function needTap(text) {
    tapNeeded = true;
    status(text || 'The browser paused the sound: tap anywhere on the desktop to turn it back on.');
    note('tap needed');
    if (document.hidden || !wanted() || now() - lastHint < 20000) return;
    lastHint = now();
    rd.toast('Tap anywhere to turn the sound back on', 4000);
  }

  // every tap may (re)start the sound: an iPhone lets only a tap resume paused audio
  function onGesture() {
    if (!wanted()) return;
    if (ctx && ctx.state !== 'running' && ctx.state !== 'closed') { try { ctx.resume().catch(() => {}); } catch (e) {} }
    if (!running && !starting && connected() && now() - lastStartFail > 10000) start();
  }
  for (const t of ['touchend', 'pointerup', 'keydown']) document.addEventListener(t, onGesture, true);

  function onContextState() {
    if (!ctx) return;
    const st = ctx.state;
    if (running || tapNeeded) note('player ' + st);
    if (st === 'running') {
      tapNeeded = false;
      if (running) status(playingText());
      else if (wanted() && !starting && connected()) start();     // a resume that waited for the browser went through
      return;
    }
    if (running && !document.hidden) {
      resumeContext(800).then((ok) => { if (!ok && running && ctx && ctx.state !== 'running') needTap(); });
    }
  }

  // a fresh stream (the old one is dropped without waiting for it to close)
  function heal(why, immediate) {
    heals++; lastHeal = why;
    const delay = immediate || !healStreak ? 0 : Math.min(10000, 1000 * 2 ** healStreak);
    healStreak++;
    clearTimeout(retryTimer);
    if (ws) { const old = ws; ws = null; try { old.close(); } catch (e) {} }
    pendingNote = 'restarted the stream';
    status('Reconnecting sound…');
    retryTimer = setTimeout(() => { if (running) { connect(); status(playingText()); } }, delay);
  }

  // the audio clock stopped although the browser says it plays: only a new player (made in a tap) helps
  function rebuild(why) {
    heals++; lastHeal = why;
    stop();
    dropContext();
    needTap('Sound stopped: tap anywhere on the desktop to turn it back on.');
  }

  setInterval(() => {
    if (!running || document.hidden) return;
    const t = now();
    if (ws && ws.readyState === 0 && t - wsSince > 6000) return heal('connect timed out');
    if (ws && ws.readyState === 1) {
      if (t - lastMsg > 2500) return heal('no sound data');        // the PC sends packets even during silence
      if (t - lastFed > 3000) return heal('decoder stalled');       // packets arrive but no sound comes out
      if (t - wsSince > 8000) healStreak = 0;                        // healthy for a while
    }
    if (!ctx) return;
    if (ctx.state !== 'running') {
      if (!tapNeeded) resumeContext(800).then((ok) => { if (!ok && running && ctx && ctx.state !== 'running') needTap(); });
      return;
    }
    if (ctx.currentTime !== clockAt) { clockAt = ctx.currentTime; clockMoved = t; }
    else if (t - clockMoved > 3000) rebuild('audio clock stopped');   // seen on iPhones after an interruption
  }, 1000);

  rd.audio = {
    start, stop, get running() { return running; }, get codec() { return codec; },
    health: () => ({ running, starting, tapNeeded, ctx: ctx ? ctx.state : 'none', socket: ws ? ws.readyState : -1,
                     msgAgo: Math.round(now() - lastMsg), fedAgo: Math.round(now() - lastFed), heals, lastHeal }),
    _test: { stall() { stallTest = true; }, context: () => ctx },
  };

  rd.on('connect', () => {
    syncToggle();
    if (!wanted() || running || starting) return;
    if (ctx && node) start();       // an earlier tap unlocked sound: pick up again without one if the browser allows it
    else status('Sound is on: tap anywhere to start it.');
  });
  rd.on('disconnect', () => { if (running || starting) stop(); if (wanted()) status('Sound resumes when you reconnect.'); });
  document.addEventListener('visibilitychange', () => {
    if (document.hidden || !running) return;
    const t = now();
    clockAt = -1; clockMoved = t;                       // timers slept in the background: not a stopped clock
    if (!ws || ws.readyState > 1 || t - lastMsg > 1500) heal('back from the background', true);
    if (ctx && ctx.state !== 'running') resumeContext(800).then((ok) => { if (!ok && running && ctx && ctx.state !== 'running') needTap(); });
  });
  if (!slot) return;
  status(wanted() ? 'Sound is on: tap anywhere to start it.' : 'Off');
}
