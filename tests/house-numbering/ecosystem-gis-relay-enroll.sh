#!/usr/bin/env bash
# Called by the staging orchestrator at project-ready, before starting the relay.
set -Eeuo pipefail
trap 'printf "GIS relay QA enrollment failed on line %s.\n" "$LINENO" >&2' ERR
test "${GITHUB_ACTIONS:-}" = true
test "${OVG_GIS_STAGING_ENV:-}" = qa
test "${OVG085_TEST_ISOLATED:-}" = 1
test -n "${COMPOSE_PROJECT_NAME:?provide the isolated Compose project name}"
witness="${1:?provide the project-ready GIS witness}"
org="$(jq -er 'select(.version==1 and .phase=="project-ready") | .gis_organization_id' "$witness")"
binding="${OVG_SURVEY_RELAY_BINDING:-gis-ecosystem-ci}"
[[ "$org" =~ ^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$ ]]
[[ "$binding" =~ ^[a-z0-9-]{1,64}$ ]]
password="$(cat "${OVG_GIS_RELAY_PASSWORD_FILE:?provide the job-local relay database password file}")"
[[ "$password" =~ ^[0-9a-f]{48,64}$ ]]
cd "$(dirname -- "${BASH_SOURCE[0]}")/../.."
docker compose -f infra/dev/compose.yaml exec -T postgres-test \
    psql -Xq -v ON_ERROR_STOP=1 -U openvietgis -d openvietgis_test \
    -v org="$org" -v binding="$binding" -v relay_pw="$password" <<'SQL'
BEGIN;
CREATE ROLE gis_ecosystem_relay_ci LOGIN PASSWORD :'relay_pw'
    NOSUPERUSER NOBYPASSRLS NOINHERIT NOCREATEDB NOCREATEROLE NOREPLICATION;
INSERT INTO house_numbering.assignment_relay_bindings
    (organization_id,login_role,binding_id,enabled,allow_completion)
VALUES (:'org'::uuid,'gis_ecosystem_relay_ci',:'binding',true,true);
GRANT USAGE ON SCHEMA house_numbering TO gis_ecosystem_relay_ci;
GRANT EXECUTE ON FUNCTION house_numbering.assignment_relay_scope()
    TO gis_ecosystem_relay_ci;
GRANT SELECT (id,organization_id,assignment_id,assignment_revision,version,kind,occurred_at)
    ON house_numbering.assignment_outbox TO gis_ecosystem_relay_ci;
GRANT SELECT, INSERT, UPDATE ON house_numbering.assignment_relay_delivery
    TO gis_ecosystem_relay_ci;
COMMIT;
SQL
