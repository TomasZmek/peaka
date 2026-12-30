// Instalovatelná aplikace a offline režim (#256): registrace service workeru, stav „data z mezipaměti“
// a mazání mezipaměti při odhlášení nebo změně uživatele.

const USER_KEY = 'peaka.offline.user';

/** `saved` = čas uložení dat, která právě vidíš bez spojení (null = data ze sítě). */
export const offline = $state<{ saved: string | null; online: boolean }>({ saved: null, online: navigator.onLine });

addEventListener('online', () => (offline.online = true));
addEventListener('offline', () => (offline.online = false));

/** Odpověď API z mezipaměti service workeru nese hlavičku x-peaka-saved. */
export function noteResponse(r: Response) {
  // čerstvá odpověď ze sítě hlavičku nemá, service worker ji dává jen do uložené kopie
  offline.saved = r.headers.get('x-peaka-saved');
}

export function registerSW() {
  if (!('serviceWorker' in navigator) || import.meta.env.DEV) return;
  navigator.serviceWorker.register('/app/sw.js', { scope: '/app/' }).catch(() => {});
}

/** Smaže data uložená pro čtení offline (odhlášení, jiný uživatel). */
export async function clearOfflineData() {
  localStorage.removeItem(USER_KEY);
  if (!('caches' in self)) return;
  for (const k of await caches.keys()) if (k.startsWith('peaka-data-')) await caches.delete(k);
}

/** Po přihlášení: data jiného uživatele (nebo sportovce) v mezipaměti zahodí. */
export function checkUser(id: string) {
  if (localStorage.getItem(USER_KEY) !== id) {
    void clearOfflineData();
    localStorage.setItem(USER_KEY, id);
  }
}

type InstallPrompt = Event & { prompt: () => Promise<void>; userChoice: Promise<{ outcome: string }> };
/** Instalace na plochu: Android a desktopový Chrome nabídnou výzvu, iOS jen ručně přes Sdílet. */
export const install = $state<{ prompt: InstallPrompt | null; installed: boolean }>({
  prompt: null,
  installed: matchMedia('(display-mode: standalone)').matches || (navigator as { standalone?: boolean }).standalone === true,
});
addEventListener('beforeinstallprompt', (e) => {
  e.preventDefault();
  install.prompt = e as InstallPrompt;
});
addEventListener('appinstalled', () => {
  install.installed = true;
  install.prompt = null;
});
