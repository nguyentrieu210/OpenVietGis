#!/usr/bin/env bash
# Run only in the disposable GitHub Actions staging job.
set -euo pipefail
umask 077
test "${GITHUB_ACTIONS:-}" = true
test "${OVG_GIS_STAGING_ENV:-}" = qa
test "${OVG085_TEST_ISOLATED:-}" = 1
test -n "${OVG_GIS_STAGING_WITNESS:?provide a new absolute path under RUNNER_TEMP}"
cd "$(dirname -- "${BASH_SOURCE[0]}")/../.."

cargo build --locked -p ovg-storage --bin ovg-migrate
OPENVIETGIS_HOUSE_NUMBERING_COMPLETION_CANDIDATE=1 \
    cargo run --locked -q -p ovg-ops -- run-with-test-database \
    cargo test --locked -p openvietgis-api-rust --test house_numbering_integration -- \
    --ignored --exact ecosystem_staging::gis_survey_lifecycle_for_ecosystem
