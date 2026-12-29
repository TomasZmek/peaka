#!/usr/bin/env bash
# Hlídá pravidla z docs/BLUEPRINT.md kap. 7.4:
# - jádro (peaka-core) nezávisí na žádném modulu,
# - modul nezávisí na jiném modulu (jen na peaka-core a cizích crate).
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
meta=$(cargo metadata --format-version 1 --no-deps)
modules=$(jq -r '.packages[] | select(.manifest_path | contains("/modules/")) | .name' <<<"$meta")

if [ -z "$modules" ]; then
  echo "žádné moduly v modules/"
fi

# peaka-core: v celém stromu závislostí (i dev) nesmí být modul
for m in $modules; do
  if cargo tree -q -p peaka-core -e normal,dev,build --prefix none | grep -q "^$m "; then
    echo "CHYBA: peaka-core závisí na modulu $m"
    fail=1
  fi
done

# modul -> jiný modul
for m in $modules; do
  for other in $modules; do
    [ "$m" = "$other" ] && continue
    if cargo tree -q -p "$m" -e normal,dev,build --prefix none | grep -q "^$other "; then
      echo "CHYBA: modul $m závisí na modulu $other"
      fail=1
    fi
  done
  echo "ok: $m závisí jen na jádře a cizích crate"
done

exit $fail
