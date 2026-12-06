#!/usr/bin/env bash
# PROBE ONLY (ci-probe branch): run every check, record failures, fail at the end.
set -uo pipefail
cd "$(dirname "$0")/.."
server=""
fails=()
cleanup() {
  if [[ -n "$server" ]]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; fi
}
trap cleanup EXIT
run() { echo "::group::PROBE $*"; if "$@"; then echo "PROBE_PASS $*"; else echo "PROBE_FAIL $*"; fails+=("$*"); fi; echo "::endgroup::"; }
port=4197
export OVG_TEST_URL="http://127.0.0.1:$port/app"
run pnpm --filter @openvietgis/frontend typecheck
export VITE_OVG_TERRA_DRAFT_VALIDATION=1
run pnpm --filter @openvietgis/frontend exec vite build
(cd apps/frontend && exec node node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port "$port" --strictPort) &
server=$!
for _ in $(seq 1 30); do curl -fsS "$OVG_TEST_URL" >/dev/null 2>&1 && break; sleep 1; done
run curl -fsS -o /dev/null "$OVG_TEST_URL"
run node apps/frontend/terra-draft-validation-smoke.mjs
export VITE_OVG_TERRA_DRAFT_VALIDATION=0
run pnpm --filter @openvietgis/frontend exec vite build
if find apps/frontend/dist/assets -maxdepth 1 -name 'TerraDraftValidation-*' | grep -q .; then
  echo "PROBE_FAIL optional engine included in default build"; fails+=("terra-in-default-build")
fi
run node apps/frontend/advanced-editor-smoke.mjs
run node apps/frontend/core-toolkit-smoke.mjs
run node apps/frontend/spatial-cache-smoke.mjs
run pnpm --filter @openvietgis/spatial-workspace test
run node --test apps/frontend/spatial-sync-core.test.mjs
export VITE_OVG_CAD_RELAY_ORIGIN=http://127.0.0.1:4281
run pnpm --filter @openvietgis/frontend exec vite build
run node apps/frontend/cad-editor-georef-smoke.mjs
run node apps/frontend/cad-spatial-linkage-smoke.mjs
run node apps/frontend/cesium-tiles-smoke.mjs
unset VITE_OVG_CAD_RELAY_ORIGIN
run pnpm --filter @openvietgis/frontend build
echo "PROBE_SUMMARY failures=${#fails[@]}"
for f in "${fails[@]}"; do echo "PROBE_SUMMARY_FAIL $f"; done
[[ ${#fails[@]} -eq 0 ]]
