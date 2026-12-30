// Snímky obrazovky do README (#204), jen ze syntetických dat. Spuštění: dev/screenshots.sh
// Čeká běžící Peaka na PEAKA_URL (prázdná data) proti mocku v režimu MOCK_DEMO=1.
const { chromium } = require('playwright');
const fs = require('fs');

const URL = process.env.PEAKA_URL || 'http://127.0.0.1:8080';
const OUT = process.env.OUT || 'docs/screenshots';
const CODE = process.env.SETUP_CODE;
const SHEET = process.env.SHEET;
const PW = 'ukazka-heslo-1234';
const LANG = process.env.LANG_UI || 'cs'; // jazyk rozhraní na snímcích (#221)

(async () => {
  const b = await chromium.launch();
  const ctx = await b.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, locale: LANG === 'en' ? 'en-GB' : 'cs-CZ' });
  const p = await ctx.newPage();
  const errors = [];
  p.on('pageerror', (e) => errors.push(e.message));

  // první spuštění a přihlášení
  const form = (o) => new URLSearchParams(o).toString();
  const h = { 'Content-Type': 'application/x-www-form-urlencoded' };
  await p.request.post(`${URL}/prvni-spusteni`, { headers: h, data: form({ code: CODE, name: 'demo', password: PW, password2: PW }), maxRedirects: 0 });
  await p.goto(`${URL}/login`);
  await p.fill('input[name=name]', 'demo');
  await p.fill('input[name=password]', PW);
  await p.click('form button');
  await p.waitForURL(/\/app/);
  const me = await (await p.request.get(`${URL}/api/v1/me`)).json();
  const api = (method, path, data) => p.request.fetch(`${URL}${path}`, { method, data, headers: { 'X-CSRF-Token': me.csrf } });
  await api('POST', '/api/v1/ucet/jazyk', { lang: LANG });

  // ukázková tabulka trenérky přes API token jako n8n
  const tok = await (await api('POST', '/api/v1/tokeny', { name: 'ukázka', scope: ['sheet:write'] })).json();
  const imp = await p.request.post(`${URL}/m/sheet/import`, { headers: { Authorization: `Bearer ${tok.value}`, 'Content-Type': 'application/json' }, data: fs.readFileSync(SHEET, 'utf8') });
  if (!imp.ok()) throw new Error('import tabulky: ' + imp.status() + ' ' + (await imp.text()));
  // mapa potřebuje dlaždice z internetu; když nejsou dostupné, modul vypneme, ať v detailu není prázdný rámeček
  if (process.env.NO_MAP === '1') await api('POST', '/api/v1/moduly/activity-map/vypnout');

  // synchronizace a dotažení detailů (kola, časové řady) několika aktivit
  await api('POST', '/sync');
  for (let i = 0; i < 3; i++) {
    await api('POST', '/api/v1/joby/garmin-bridge/detaily');
    await p.waitForTimeout(4000);
  }
  await api('POST', '/api/v1/joby/plan-parser/prevod');
  // další data z Garminu: metriky zdraví, predikce, profil, zóny, vážení, závody, kalendář hodinek (#293)
  for (const job of ['zdravi', 'predikce', 'profil', 'zony', 'vaha', 'zavody', 'hodinky', 'kalendar']) {
    await api('POST', `/api/v1/joby/garmin-bridge/${job}`);
  }
  await p.waitForTimeout(3000);
  // AI rozbor proti falešnému modelu v mocku (jen vymyšlený text)
  const ai = await api('PUT', '/m/ai-analysis/nastaveni', { base: `${process.env.MOCK_URL || 'http://127.0.0.1:8010'}/llm/v1`, model: 'mock', lang: LANG });
  if (ai.ok()) await api('POST', '/m/ai-analysis/analyzovat');
  else console.log('AI rozbor: ', ai.status(), await ai.text());

  const shot = async (path, name, opts = {}) => {
    await p.goto(`${URL}${path}`);
    await p.waitForLoadState('networkidle');
    await p.waitForTimeout(1200);
    await p.screenshot({ path: `${OUT}/${name}.png`, ...opts });
    console.log('ok', name);
  };
  fs.mkdirSync(OUT, { recursive: true });
  await shot('/app/', 'dashboard');
  await shot('/app/aktivity', 'activities');
  const list = await (await p.request.get(`${URL}/api/v1/aktivity?typ=beh`)).json();
  const run = list.items.find((a) => /Dlouhý|Long run/.test(a.name)) || list.items[0];
  if (run) {
    // vyšší okno, ať je celá mapa trasy i s grafy
    await p.setViewportSize({ width: 1440, height: 1240 });
    await shot(`/app/aktivity/${encodeURIComponent(run.id)}`, 'activity');
    await p.setViewportSize({ width: 1440, height: 900 });
  }
  await shot('/app/kalendar', 'calendar');
  await shot('/app/m/progress', 'progress');
  await shot('/app/m/readiness', 'readiness');
  await shot('/app/m/race-prep', 'race-prep');
  await shot('/app/moduly', 'modules');
  // nové obrazovky (#293)
  const races = await (await api('GET', '/api/v1/zavody')).json();
  const today = new Date().toISOString().slice(0, 10);
  const list2 = (Array.isArray(races) ? races : races.items ?? races.races ?? []).filter((r) => r.date >= today);
  const race = list2.sort((a, b) => a.date.localeCompare(b.date))[0];
  if (race) {
    await p.setViewportSize({ width: 1440, height: 1500 });
    await shot(`/app/zavody/${encodeURIComponent(race.id)}`, 'race');
    await p.setViewportSize({ width: 1440, height: 900 });
  } else console.log('žádný budoucí závod, snímek race chybí');
  await shot('/app/m/costs', 'costs');
  await shot('/app/m/ai-analysis', 'ai-analysis');
  await shot('/app/m/body', 'body');
  await shot('/app/m/sheet', 'sheet');

  // tmavý režim
  await p.evaluate(() => localStorage.setItem('runlab-theme', 'dark'));
  await shot('/app/', 'dashboard-dark');
  await p.evaluate(() => localStorage.removeItem('runlab-theme'));

  // telefon
  const m = await b.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, storageState: await ctx.storageState() });
  const mp = await m.newPage();
  await mp.goto(`${URL}/app/`);
  await mp.waitForLoadState('networkidle');
  await mp.waitForTimeout(1200);
  await mp.screenshot({ path: `${OUT}/mobile.png` });
  console.log('ok mobile');

  if (errors.length) console.log('chyby na stránce:', errors);
  await b.close();
})();
