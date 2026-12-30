// Service worker instalovatelné aplikace (#256).
// - obal aplikace (index.html a assets/) pro spuštění bez sítě,
// - poslední odpovědi Přehledu a Kalendáře (a /me, /nav, bez kterých se aplikace nenačte) pro čtení offline.
// Vždy se nejdřív ptá sítě; uložené se použije jen bez spojení a odpověď nese hlavičku x-peaka-saved
// (čas uložení), podle které aplikace ukáže „offline, data z …“. Nic jiného se neukládá: ostatní API,
// zápisy ani přihlášení. Při odhlášení nebo změně uživatele aplikace mezipaměť smaže (lib/offline).
const VERSION = 'v1';
const SHELL = `peaka-shell-${VERSION}`;
const DATA = `peaka-data-${VERSION}`;
const API = ['/api/v1/me', '/api/v1/nav', '/api/v1/prehled', '/api/v1/kalendar'];

self.addEventListener('install', () => self.skipWaiting());

self.addEventListener('activate', (e) => {
  e.waitUntil(
    (async () => {
      for (const k of await caches.keys()) if (k.startsWith('peaka-') && k !== SHELL && k !== DATA) await caches.delete(k);
      await self.clients.claim();
    })(),
  );
});

const fresh = (r) => r && r.ok && r.type === 'basic' && !r.redirected;

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== location.origin) return;

  // stránky aplikace: síť, bez spojení uložený index.html (směrování dělá aplikace)
  if (req.mode === 'navigate' && url.pathname.startsWith('/app')) {
    e.respondWith(
      fetch(req)
        .then((r) => {
          if (fresh(r) && (r.headers.get('content-type') || '').startsWith('text/html')) {
            const copy = r.clone();
            caches.open(SHELL).then((c) => c.put('/app/', copy));
          }
          return r;
        })
        .catch(async () => (await caches.match('/app/', { cacheName: SHELL })) || offlinePage()),
    );
    return;
  }

  // soubory buildu mají v názvu otisk obsahu: stačí je jednou uložit
  if (url.pathname.startsWith('/app/assets/')) {
    e.respondWith(
      caches.open(SHELL).then(async (c) => {
        const hit = await c.match(req);
        if (hit) return hit;
        const r = await fetch(req);
        if (fresh(r)) c.put(req, r.clone());
        return r;
      }),
    );
    return;
  }

  if (API.includes(url.pathname)) {
    e.respondWith(
      fetch(req)
        .then(async (r) => {
          if (fresh(r) && (r.headers.get('content-type') || '').includes('application/json')) {
            const body = await r.clone().arrayBuffer();
            const headers = new Headers(r.headers);
            headers.set('x-peaka-saved', new Date().toISOString());
            const c = await caches.open(DATA);
            await c.put(req, new Response(body, { status: 200, headers }));
          }
          return r;
        })
        .catch(async () => {
          const hit = await caches.match(req, { cacheName: DATA });
          if (hit) return hit;
          throw new TypeError('offline');
        }),
    );
  }
});

function offlinePage() {
  const html =
    '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">' +
    '<title>Peaka</title><body style="font-family:system-ui;padding:32px;color:#475569">' +
    '<p>Peaka je bez spojení. / Peaka is offline.</p><p><a href="/app/">Zkusit znovu / Retry</a></p>';
  return new Response(html, { status: 503, headers: { 'content-type': 'text/html; charset=utf-8' } });
}
