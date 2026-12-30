// Ikony instalovatelné aplikace (#256) z loga: node scripts/icons.cjs → public/icons/*.png.
// any = logo se zaoblenými rohy na průhledném pozadí; maskable a apple = plná barva, logo v bezpečné zóně
// (systém si tvar ořízne sám).
const { chromium } = require('playwright');
const path = require('path');

const ACCENT = '#EA580C';
const mark = (s) => `<path d="M7 19c3-8 6-10 7-10s2 6 7-1" stroke="#fff" stroke-width="2.4" fill="none" stroke-linecap="round" transform="${s}"/>`;
const any = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28"><rect width="28" height="28" rx="8" fill="${ACCENT}"/>${mark('')}</svg>`;
// bezpečná zóna maskable ikony je kruh o průměru 80 %: logo zmenšené na 60 % uprostřed
const full = (k) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28"><rect width="28" height="28" fill="${ACCENT}"/>${mark(`translate(14 14) scale(${k}) translate(-14 -14)`)}</svg>`;

const out = [
  ['icon-192.png', 192, any],
  ['icon-512.png', 512, any],
  ['icon-maskable-512.png', 512, full(0.75)],
  ['apple-touch-icon.png', 180, full(0.85)],
];

(async () => {
  const b = await chromium.launch();
  const p = await b.newPage();
  for (const [name, size, svg] of out) {
    await p.setViewportSize({ width: size, height: size });
    await p.setContent(`<style>html,body{margin:0;background:transparent}svg{display:block;width:${size}px;height:${size}px}</style>${svg}`);
    await p.screenshot({ path: path.join(__dirname, '..', 'public', 'icons', name), omitBackground: true });
    console.log('ok', name);
  }
  await b.close();
})();
