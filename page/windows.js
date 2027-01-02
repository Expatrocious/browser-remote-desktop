import { Bell } from './util.js';

// All windows at once, as the desktop itself shows them. Meanwhile the whole desktop is to be seen; then, on a phone, the
// window that was picked, or what was there before.
export class Windows extends Bell {
  constructor(rd) {
    super();
    this.rd = rd;
    this.there = this.open = false;
    rd.link.on('overview', (m) => {
      const was = this.open;
      this.there = !!m.available;
      this.open = !!m.open;
      if (was && !m.open) this.closed();
      this.ring('change');
    });
  }

  // The next workspace, or the one before. (Where the desktop can't be told: by the wheel, which means that on many.)
  async step(by) {
    const { link, send, toast } = this.rd;
    try {
      const s = await link.ask({ do: 'space', by });
      toast(s.of > 1 ? `Workspace ${s.name}` : 'No other workspace is in use', 1100);
    } catch { send.key(125, true); send.wheel(0, by); send.key(125, false); }
  }

  async toggle() {
    const { link, screen, toast } = this.rd;
    if (!link.up || this.busy) return;
    if (!this.there) { toast('This desktop can’t show all windows at once'); return; }
    this.busy = true;
    try {
      if (this.open) { await link.ask({ do: 'overview', action: 'close' }); return; }
      const before = { view: { ...screen.view }, zoomed: screen.zoom > 1.01 };
      screen.zoomTo(1);
      const front = link.ask({ do: 'window' }).catch(() => null);
      const now = link.ask({ do: 'overview', action: 'open' });
      before.id = (await front)?.id;
      this.before = before;
      await now;
    } catch (e) { toast(`That did not work: ${e.message}`, 4000); this.back(); } finally { this.busy = false; }
  }

  async closed() {
    const b = this.before;
    if (!b) return;
    const w = this.rd.byMouse ? null : await this.rd.link.ask({ do: 'window', after: 60 }).catch(() => null);
    if (w?.w && w.id !== b.id) { this.before = null; this.rd.screen.frameOn(w); } else this.back();
  }

  back() {
    const b = this.before;
    this.before = null;
    if (b?.zoomed) this.rd.screen.glide(b.view.x, b.view.y, b.view.scale);
  }
}
