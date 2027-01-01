// Volání JSON API jádra. Relace je v cookie; zápisy nesou hlavičku X-CSRF-Token.
// Chybové hlášky serveru se překládají přes ts() (#220).
import { ts } from './i18n.svelte';
import { clearOfflineData, noteResponse } from './offline.svelte';

export type Me = { name: string; role: string; csrf: string; can: { sync: boolean; users: boolean; tokens: boolean; activities: boolean; wellness: boolean; profile: boolean; food: boolean }; athlete: number; lang: string | null; avatar: string | null; version: string };
/** Položka menu (#194): `stranka` = odkaz na stránce `parent` (Import souboru u Aktivit…), ne v menu. */
export type NavItem = { label: string; href: string; group: 'hlavni' | 'analyza' | 'nastaveni' | 'stranka'; legacy: boolean; parent?: string; icon: string };

let csrf = '';

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

/** Nepřihlášený uživatel jde na přihlášení a pak zpět na aktuální stránku. */
export function toLogin(): never {
  location.href = '/login?next=' + encodeURIComponent(location.pathname + location.search);
  throw new ApiError(401, 'nepřihlášeno');
}

async function request<T>(method: string, url: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  if (method !== 'GET') headers['X-CSRF-Token'] = csrf;
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const r = await fetch(url, { method, headers, credentials: 'same-origin', body: body === undefined ? undefined : JSON.stringify(body) });
  if (r.status === 401) toLogin();
  if (method === 'GET') noteResponse(r);
  if (!r.ok) {
    const text = await r.text();
    let msg = text || r.statusText;
    try {
      msg = JSON.parse(text).error ?? msg;
    } catch {
      /* odpověď není JSON */
    }
    throw new ApiError(r.status, ts(msg));
  }
  const type = r.headers.get('content-type') ?? '';
  return (type.includes('application/json') ? await r.json() : await r.text()) as T;
}

export const get = <T>(url: string) => request<T>('GET', url);

/** Nahrání souboru jako těla požadavku (např. PDF protokolu). */
export async function upload<T>(url: string, file: File): Promise<T> {
  const r = await fetch(url, {
    method: 'POST',
    headers: { Accept: 'application/json', 'X-CSRF-Token': csrf, 'Content-Type': file.type || 'application/octet-stream' },
    credentials: 'same-origin',
    body: file,
  });
  if (r.status === 401) toLogin();
  const text = await r.text();
  if (!r.ok) {
    let msg = text || r.statusText;
    try {
      msg = JSON.parse(text).error ?? msg;
    } catch {
      /* odpověď není JSON */
    }
    throw new ApiError(r.status, ts(msg));
  }
  return JSON.parse(text) as T;
}
export const post = <T>(url: string, body?: unknown) => request<T>('POST', url, body);
export const del = <T>(url: string) => request<T>('DELETE', url);

export async function loadMe(): Promise<Me> {
  const me = await get<Me>('/api/v1/me');
  csrf = me.csrf;
  return me;
}

export async function logout() {
  // data pro čtení offline nesmí zůstat v zařízení po odhlášení (#256)
  await clearOfflineData();
  await post('/odhlasit');
  location.href = '/login?next=' + encodeURIComponent('/app/');
}
export const put = <T>(url: string, body?: unknown) => request<T>('PUT', url, body);
