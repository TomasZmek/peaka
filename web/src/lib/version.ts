// Nová verze na serveru (#272): otevřený panel se starou aplikací by volal nové API a stránky by se
// rozbíjely. Aplikace si občas stáhne /app/ a ověří, že pořád odkazuje na její vlastní skript
// (otisk v názvu souboru). Když ne, další přechod mezi stránkami udělá plným načtením.

const CHECK_MS = 5 * 60 * 1000;
/** Název vlastního skriptu (`index-AbC123.js`); ve vývoji `null`, tam se nic nekontroluje. */
const own = import.meta.env.DEV ? null : (new URL(import.meta.url).pathname.split('/').pop() ?? null);
let last = 0;
let stale = false;

/** Je na serveru jiný build než ten, který běží? */
export const isStale = () => stale;

/** Zjistí na pozadí, jestli server nemá nový build (nejvýš jednou za 5 minut, `force` hned). */
export async function checkVersion(force = false) {
  if (!own || stale || (!force && Date.now() - last < CHECK_MS)) return;
  last = Date.now();
  try {
    const r = await fetch('/app/', { cache: 'no-store', credentials: 'same-origin' });
    if (!r.ok) return;
    const html = await r.text();
    // odpověď je index.html s odkazem na skript; jiná odpověď (přihlášení) nic neříká
    if (html.includes('/assets/index-') && !html.includes(own)) stale = true;
  } catch {
    /* bez sítě nic */
  }
}

// část aplikace (kód nebo styl stránky) nejde načíst: server má nový build, načíst stránku znovu, jen jednou
addEventListener('vite:preloadError', (e) => {
  if (sessionStorage.getItem('peaka-reload') === location.href) return;
  sessionStorage.setItem('peaka-reload', location.href);
  e.preventDefault();
  location.reload();
});
addEventListener('load', () => setTimeout(() => sessionStorage.removeItem('peaka-reload'), 10_000));
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible') void checkVersion(true);
});
