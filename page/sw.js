// Keeps the page itself, so it opens at once, even before the computer answers. What it keeps is looked after every time
// it is opened; and the page itself asks for a newer one when the computer has one.
const KEPT = 'desktop-page';
self.addEventListener('install', (e) => {
  self.skipWaiting();
  // (the page that brought us here came without us)
  e.waitUntil(fetch('/').then(async (r) => { if (r.ok && !r.redirected) await (await caches.open(KEPT)).put('/', r); }).catch(() => {}));
});
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', (e) => {
  if (e.request.mode !== 'navigate' || new URL(e.request.url).pathname !== '/') return;
  e.respondWith((async () => {
    const box = await caches.open(KEPT), kept = await box.match('/');
    const fresh = fetch(e.request).then(async (r) => {
      // (not the way to the sign-in page)
      if (r.ok && !r.redirected && r.type === 'basic') await box.put('/', r.clone());
      return r;
    });
    if (!kept) return fresh;
    e.waitUntil(fresh.catch(() => {}));
    return kept;
  })());
});
