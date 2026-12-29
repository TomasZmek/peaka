#!/usr/bin/env bash
# Snímky obrazovky do README (#204) z vymyšlených dat: mock v režimu MOCK_DEMO=1, ukázková tabulka
# (dev/demo_sheet.py), prázdná data v dočasné složce. Potřebuje sestavený web (web/dist),
# Python s fastapi a uvicornem a Playwright pro Node. Výstup: docs/screenshots/*.png
#   dev/screenshots.sh            # NO_MAP=1 dev/screenshots.sh, když nejsou dostupné dlaždice OSM
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null; rm -rf "$tmp"' EXIT
cargo build -q -p runlab-app
(cd dev && MOCK_DEMO=1 python3 -m uvicorn mock_garmin:app --port 8010 --log-level warning) &
python3 dev/demo_sheet.py > "$tmp/sheet.json"
RUNLAB_DATA="$tmp/data" GARMIN_URL=http://127.0.0.1:8010 GARMIN_API_KEY=$(printf 'k%.0s' {1..40}) \
  BIND=127.0.0.1:8090 SYNC_FROM=$(date -d '-365 days' +%F) RUST_LOG=warn target/debug/runlab > "$tmp/runlab.log" 2>&1 &
for _ in $(seq 1 30); do grep -qs 'jednorázový kód' "$tmp/runlab.log" && break; sleep 1; done
code=$(grep -o 'jednorázový kód: [A-Za-z0-9-]*' "$tmp/runlab.log" | head -1 | cut -d' ' -f3)
RUNLAB_URL=http://127.0.0.1:8090 SETUP_CODE="$code" SHEET="$tmp/sheet.json" node dev/screenshots.js
# menší soubory: paleta 256 barev (u snímků rozhraní bez viditelné ztráty), když je k dispozici Pillow
python3 - <<'PY' || true
import glob
from PIL import Image
for f in glob.glob("docs/screenshots/*.png"):
    Image.open(f).convert("RGB").quantize(256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(f, optimize=True)
PY
