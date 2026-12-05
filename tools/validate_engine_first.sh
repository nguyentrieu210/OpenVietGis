#!/usr/bin/env bash
# Isolated Chromium/API-fixture regression. Run in a clean development checkout.
# No live server, DB, credentials or production data are used.
set -euo pipefail
cd "$(dirname "$0")/.."
server=""
cleanup() {
  if [[ -n "$server" ]]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; fi
}
trap cleanup EXIT
port=4197
# The built app lives at /app (route-compat.ts); a non-root base cannot be reloaded there.
export OVG_TEST_URL="http://127.0.0.1:$port/app"
pnpm --filter @openvietgis/frontend typecheck
export VITE_OVG_TERRA_DRAFT_VALIDATION=1
pnpm --filter @openvietgis/frontend exec vite build
# vite preview needs an existing dist; it serves the later rebuilds from disk.
(cd apps/frontend && exec node node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port "$port" --strictPort) &
server=$!
for _ in $(seq 1 30); do curl -fsS "$OVG_TEST_URL" >/dev/null 2>&1 && break; sleep 1; done
curl -fsS "$OVG_TEST_URL" >/dev/null
node apps/frontend/terra-draft-validation-smoke.mjs
export VITE_OVG_TERRA_DRAFT_VALIDATION=0
pnpm --filter @openvietgis/frontend exec vite build
if find apps/frontend/dist/assets -maxdepth 1 -name 'TerraDraftValidation-*' | grep -q .; then
  echo "ERROR: optional engine included in default build"; exit 1
fi
node apps/frontend/advanced-editor-smoke.mjs
node apps/frontend/core-toolkit-smoke.mjs
node apps/frontend/spatial-cache-smoke.mjs
pnpm --filter @openvietgis/spatial-workspace test
node --test apps/frontend/spatial-sync-core.test.mjs

# Mock relay is isolated on another loopback origin; no external CAD fetches.
export VITE_OVG_CAD_RELAY_ORIGIN=http://127.0.0.1:4281
pnpm --filter @openvietgis/frontend exec vite build
node apps/frontend/cad-editor-georef-smoke.mjs
node apps/frontend/cad-spatial-linkage-smoke.mjs
node apps/frontend/cesium-tiles-smoke.mjs
unset VITE_OVG_CAD_RELAY_ORIGIN
pnpm --filter @openvietgis/frontend build
