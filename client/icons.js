// One small set of line icons for the whole client, drawn in the text colour (currentColor).
// Text symbols (× ← ⌨ ▣ ⤢ ▸) render differently on every phone and font, often thin or as
// emoji; these look the same everywhere. icon('close') returns a fresh <svg> each call.
const PATHS = {
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  chevronLeft: '<path d="M14.5 6l-6 6 6 6"/>',
  chevronRight: '<path d="M9.5 6l6 6-6 6"/>',
  arrowUp: '<path d="M12 19V5M6 11l6-6 6 6"/>',
  arrowDown: '<path d="M12 5v14M6 13l6 6 6-6"/>',
  arrowLeft: '<path d="M19 12H5M11 6l-6 6 6 6"/>',
  arrowRight: '<path d="M5 12h14M13 6l6 6-6 6"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  minus: '<path d="M5 12h14"/>',
  // the overview map: a screen with the visible part boxed
  map: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><rect x="11" y="9" width="6.5" height="5.5" rx="1" fill="currentColor" stroke="none"/>',
  // back to the whole screen: four corners pointing out
  fit: '<path d="M4 9V5.5A1.5 1.5 0 015.5 4H9M15 4h3.5A1.5 1.5 0 0120 5.5V9M20 15v3.5a1.5 1.5 0 01-1.5 1.5H15M9 20H5.5A1.5 1.5 0 014 18.5V15"/>',
  keyboard: '<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M8 14h8"/>',
  keyboardHide: '<rect x="2.5" y="4" width="19" height="11" rx="2.5"/><path d="M6.5 8h.01M10 8h.01M14 8h.01M17.5 8h.01M8 11.5h8M9 19l3 2.5 3-2.5"/>',
  keyboardShow: '<rect x="2.5" y="9" width="19" height="11" rx="2.5"/><path d="M6.5 13h.01M10 13h.01M14 13h.01M17.5 13h.01M8 16.5h8M9 5.5L12 3l3 2.5"/>',
  folder: '<path d="M3.5 7.5A2 2 0 015.5 5.5h3.6l2 2.2h7.4a2 2 0 012 2v7.8a2 2 0 01-2 2h-13a2 2 0 01-2-2z"/>',
  file: '<path d="M7 3.5h6.5L18.5 8.5v10a2 2 0 01-2 2h-9.5a2 2 0 01-2-2v-13a2 2 0 012-2z"/><path d="M13.5 3.5v5h5"/>',
  folderUp: '<path d="M12 18V8M7.5 12.5L12 8l4.5 4.5"/>',
  upload: '<path d="M12 15V4M7.5 8.5L12 4l4.5 4.5M5 15v3a2 2 0 002 2h10a2 2 0 002-2v-3"/>',
  monitor: '<rect x="2.5" y="4" width="19" height="13" rx="2.5"/><path d="M8.5 21h7M12 17v4"/>',
};

const NS = 'http://www.w3.org/2000/svg';

export function icon(name, size = 20, strokeWidth = 1.9) {
  const s = document.createElementNS(NS, 'svg');
  s.setAttribute('viewBox', '0 0 24 24');
  s.setAttribute('width', size);
  s.setAttribute('height', size);
  s.setAttribute('fill', 'none');
  s.setAttribute('stroke', 'currentColor');
  s.setAttribute('stroke-width', strokeWidth);
  s.setAttribute('stroke-linecap', 'round');
  s.setAttribute('stroke-linejoin', 'round');
  s.setAttribute('aria-hidden', 'true');
  s.setAttribute('focusable', 'false');
  s.classList.add('rd-ico');
  s.innerHTML = PATHS[name] || '';
  return s;
}
