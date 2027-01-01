// The picture as video (H.264) instead of thousands of small JPEGs.
//
// wayvnc encodes it on the graphics chip when it runs with --gpu: a full 4K change is about an
// eighth of the size and takes a third of the time, which is what makes a far-away phone feel
// quick. noVNC asks for it by itself wherever the browser can decode it. This module
//   * tells the decoder the colours (BT.709 with the tone curve of a screen, limited range): Chromium
//     ignores what the stream says about them, and black came out as dark grey;
//   * marks the page with the class rd-video while pictures come as video;
//   * watches that pictures really come out. If they don't, it connects again, and if that
//     doesn't help either, this device goes back to still pictures for good (the menu has a switch),
//     so a browser with a broken decoder never ends up with a frozen desktop.
const H264 = 50;
const COLOURS = { primaries: 'bt709', transfer: 'iec61966-2-1', matrix: 'bt709', fullRange: false };
const PATIENCE = 4000;      // ms with pictures going in and none coming out
const AGAIN = 120000;       // a second failure within this time is not a coincidence

export function init(rd) {
  const on = () => rd.settings.get('video', 'on') !== 'off';
  let waiting = 0, lastFailure = -Infinity, busy = false;

  const send = rd.RFB.messages.clientEncodings;
  rd.RFB.messages.clientEncodings = (sock, encs) => send.call(rd.RFB.messages, sock, on() ? encs : encs.filter((e) => e !== H264));

  function failed(why) {
    if (busy || !on()) return;
    busy = true; waiting = 0;
    console.warn('remote desktop: video picture failed:', why);
    if (performance.now() - lastFailure < AGAIN) {
      rd.settings.set('video', 'off');
      rd.toast('Video does not work in this browser. Using still pictures.');
    }
    lastFailure = performance.now();
    rd.reconnect();
  }

  // set here and not when the file loads: noVNC tries the browser's decoder while it loads
  const Real = window.VideoDecoder;
  if (Real) {
    window.VideoDecoder = class extends Real {
      constructor(o) {
        super({ output: (f) => { waiting = 0; if (rd.rfb) document.body.classList.add('rd-video'); o.output(f); }, error: (e) => failed(e.message) });
      }
      configure(c) { super.configure(/^avc1/.test(c.codec) && !c.colorSpace ? { ...c, colorSpace: COLOURS } : c); }
      decode(chunk) { waiting = waiting || performance.now(); super.decode(chunk); }
    };
  }
  setInterval(() => {
    if (document.hidden) { waiting = 0; return; }        // a hidden page may be slowed down
    if (waiting && performance.now() - waiting > PATIENCE) failed('no picture came out');
  }, 1000);
  rd.on('connect', () => { busy = false; waiting = 0; });
  rd.on('disconnect', () => { waiting = 0; document.body.classList.remove('rd-video'); });

  rd.video = {
    on,
    possible: !!Real,
    running: () => { const d = rd.rfb && rd.rfb._decoders && rd.rfb._decoders[H264]; return !!(d && Object.keys(d._contexts || {}).length); },
    set(v) { rd.settings.set('video', v ? 'on' : 'off'); lastFailure = -Infinity; if (rd.connected()) rd.reconnect(); },
  };
}
