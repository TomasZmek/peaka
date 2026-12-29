// Sdílené menu (#194): načte ho App, čtou ho Sidebar, karty Nastavení a odkazy na stránkách.
import type { NavItem } from './api';
import { route } from './router.svelte';

export const navState = $state({ items: [] as NavItem[] });

/** Cesta aplikace (`/aktivity`) z odkazu menu (`/app/aktivity`). */
export const appPath = (href: string) => href.replace(/^\/app/, '') || '/';

/** Je odkaz aktivní (stejná stránka nebo její podstránka)? */
export function isActive(href: string): boolean {
  const here = '/app' + route.path;
  return href === '/app/' ? here === '/app/' : here === href || here.startsWith(href + '/');
}

export const settingsItems = () => navState.items.filter((i) => i.group === 'nastaveni');
export const pageLinks = (parent: string) => navState.items.filter((i) => i.group === 'stranka' && i.parent === parent);
