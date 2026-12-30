// Světlý / tmavý režim: podle systému, nebo ručně (uloženo v prohlížeči).

type Mode = 'system' | 'light' | 'dark';
const KEY = 'runlab-theme';
const media = matchMedia('(prefers-color-scheme: dark)');

export const theme = $state({ mode: (localStorage.getItem(KEY) as Mode | null) ?? 'system' });

function apply() {
  const dark = theme.mode === 'dark' || (theme.mode === 'system' && media.matches);
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  // barva stavového řádku telefonu a okna nainstalované aplikace podle zvoleného vzhledu (#256)
  for (const m of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    m.content = dark ? '#111827' : '#ffffff';
    m.removeAttribute('media');
  }
}

export function setMode(mode: Mode) {
  theme.mode = mode;
  if (mode === 'system') localStorage.removeItem(KEY);
  else localStorage.setItem(KEY, mode);
  apply();
}

media.addEventListener('change', apply);
apply();
