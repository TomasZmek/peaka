// Ukázkový widget Peaky pro Scriptable (iOS) nad GET /api/v1/widget (#257).
// 1) V Peace: Nastavení → Tokeny → nový token jen s oprávněním widget:read.
// 2) Ve Scriptable nový skript s tímto obsahem, widget na plochu, Parameter = token.
// 3) PEAKA = adresa, na které telefon Peaku vidí (Tailscale nebo reverzní proxy s HTTPS).
const PEAKA = 'https://peaka.example';
const token = args.widgetParameter || '';

const r = new Request(`${PEAKA}/api/v1/widget`);
r.headers = { Authorization: `Bearer ${token}`, Accept: 'application/json' };
let d;
try {
  d = await r.loadJSON();
} catch (e) {
  d = null;
}

const w = new ListWidget();
w.backgroundColor = Color.dynamic(new Color('#ffffff'), new Color('#111827'));
const text = (s, size = 12, bold = false, color) => {
  const t = w.addText(s);
  t.font = bold ? Font.boldSystemFont(size) : Font.systemFont(size);
  t.textColor = color || Color.dynamic(new Color('#0f172a'), new Color('#f1f5f9'));
  t.lineLimit = 2;
  return t;
};
const muted = Color.dynamic(new Color('#64748b'), new Color('#94a3b8'));

if (!d || !d.today) {
  text('Peaka', 14, true);
  text('Bez spojení', 12, false, muted);
} else {
  text(d.today.label, 11, true, new Color('#EA580C'));
  const item = d.today.items[0];
  text(item ? item.text : '—', 14, true);
  if (item && (item.activity || item.watch)) text(item.activity || item.watch, 11, false, muted);
  w.addSpacer(6);
  text(`${d.week.km_text} · ${d.week.text}`, 11, false, muted);
  if (d.next_race) text(`${d.next_race.name}: ${d.next_race.days_text}`, 11, false, muted);
}
w.refreshAfterDate = new Date(Date.now() + 15 * 60 * 1000);
if (config.runsInWidget) Script.setWidget(w);
else await w.presentSmall();
Script.complete();
