#!/usr/bin/env bash
# Run after the real House Numbering HTTP regression on the job's own PostGIS.
set -Eeuo pipefail
umask 077
phase='fixture setup'
trap 'printf "Survey relay fixture failed during %s at line %s.\n" "$phase" "$LINENO" >&2' ERR

test "${GITHUB_ACTIONS:-}" = true
test "${COMPOSE_PROJECT_NAME:-}" = openvietgis-survey-assignment-ci
framework="${1:?provide the pinned Framework checkout}"
framework_sha=afc471ea4a0fadf99d2cacacaa9b3b518c26e105
test "$(git -C "$framework" rev-parse HEAD)" = "$framework_sha"
scratch="$(mktemp -d "${RUNNER_TEMP:?}/ovg-survey-relay.XXXXXX")"
ops="$PWD/target/debug/ovg-ops"

database() {
    local db="$1"
    shift
    docker compose -f infra/dev/compose.yaml exec -T postgres-test \
        psql -XqAt -v ON_ERROR_STOP=1 -U openvietgis -d "$db" "$@"
}

gis() { database openvietgis_test "$@"; }

relay_sql() {
    PGPASSWORD="$relay_password" docker compose -f infra/dev/compose.yaml exec -T \
        -e PGPASSWORD postgres-test psql -XqAt -v ON_ERROR_STOP=1 \
        -h 127.0.0.1 -U gis_survey_relay_ci -d openvietgis_test "$@"
}

# These events came from the successful assignment routes in the preceding test.
org="${OVG_SURVEY_RELAY_FIXTURE_ORG:-$(gis -c 'SELECT DISTINCT organization_id FROM house_numbering.assignment_outbox')}"
uuid_pattern='^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
completion_event=''
if [[ "${OVG_SURVEY_RELAY_FIXTURE_COMPLETION:-false}" == true ]]; then
    test "${GITHUB_EVENT_NAME:-}" = workflow_dispatch
    # Select the single event emitted by the preceding GIS manager request.
    witness="$(gis -F '|' -c "SELECT e.organization_id, e.id, e.assignment_id
        FROM house_numbering.assignment_outbox e
        JOIN house_numbering.assignment_completions c
        ON (e.organization_id,e.project_id,e.assignment_id,e.assignment_revision) =
           (c.organization_id,c.project_id,c.assignment_id,c.completion_revision)
        WHERE e.kind='survey_completed' AND e.assignment_revision=4")"
    [[ "$witness" != *$'\n'* ]]
    IFS='|' read -r org completion_event assignment <<<"$witness"
    [[ "$org" =~ $uuid_pattern && "$completion_event" =~ $uuid_pattern && "$assignment" =~ $uuid_pattern ]]
    gis -v org="$org" <<'SQL'
DELETE FROM house_numbering.assignment_relay_bindings
WHERE organization_id=:'org'::uuid AND binding_id='completion-stage';
SQL
fi
[[ "$org" =~ $uuid_pattern ]]
events="$(gis -v org="$org" <<'SQL'
SELECT count(*) FROM house_numbering.assignment_outbox
WHERE organization_id=:'org'::uuid AND kind='survey_assigned';
SQL
)"
test "$events" -gt 1
tenant="$(gis -c 'SELECT gen_random_uuid()')"
relay_password="$(openssl rand -hex 24)"
framework_password="$(openssl rand -hex 24)"
auth_key="$(openssl rand -hex 32)"
openssl rand -hex 32 > "$scratch/signing-key"
openssl rand -hex 32 > "$scratch/wrong-key"

gis -v org="$org" -v relay_pw="$relay_password" -v framework_pw="$framework_password" <<'SQL'
CREATE ROLE gis_survey_relay_ci LOGIN PASSWORD :'relay_pw' NOSUPERUSER NOBYPASSRLS NOINHERIT;
CREATE ROLE ovf_survey_relay_ci LOGIN PASSWORD :'framework_pw' NOSUPERUSER NOBYPASSRLS;
CREATE DATABASE ovf_survey_relay OWNER ovf_survey_relay_ci;
INSERT INTO house_numbering.assignment_relay_bindings
    (organization_id,login_role,binding_id,enabled)
VALUES (:'org'::uuid,'gis_survey_relay_ci','gis-ci',true);
GRANT USAGE ON SCHEMA house_numbering TO gis_survey_relay_ci;
GRANT EXECUTE ON FUNCTION house_numbering.assignment_relay_scope() TO gis_survey_relay_ci;
GRANT SELECT (id,organization_id,assignment_id,assignment_revision,version,kind,occurred_at)
    ON house_numbering.assignment_outbox TO gis_survey_relay_ci;
GRANT SELECT, INSERT, UPDATE ON house_numbering.assignment_relay_delivery TO gis_survey_relay_ci;

-- An unrelated organization must stay invisible even when it has a queued row.
WITH foreign_org AS (
    INSERT INTO org.organizations(id,name,slug,status,created_by_actor_type,created_at,updated_at)
    VALUES (gen_random_uuid(),'Foreign CI scope','foreign-survey-relay','active','system',now(),now())
    RETURNING id
), foreign_project AS (
    INSERT INTO workspace.projects
      (id,organization_id,name,slug,status,created_by_actor_type,created_at,updated_at)
    SELECT gen_random_uuid(),id,'Foreign project','foreign-project','active','system',now(),now()
    FROM foreign_org RETURNING id,organization_id
), foreign_assignment AS (
    INSERT INTO house_numbering.assignments
      (id,organization_id,project_id,scope_kind,scope_id,assignee_actor_id,
       starts_on,revision,created_by_actor_id,created_at,updated_at)
    SELECT gen_random_uuid(),organization_id,id,'route',gen_random_uuid(),gen_random_uuid(),
           CURRENT_DATE,1,gen_random_uuid(),now(),now() FROM foreign_project
    RETURNING id,organization_id,project_id
)
INSERT INTO house_numbering.assignment_outbox
    (organization_id,project_id,assignment_id,assignment_revision,occurred_at)
SELECT organization_id,project_id,id,1,now() FROM foreign_assignment;
SQL

export OVG_SURVEY_RELAY_DATABASE_URL="postgres://gis_survey_relay_ci:$relay_password@127.0.0.1:54330/openvietgis_test"
export OVG_SURVEY_RELAY_FRAMEWORK_ORIGIN=https://127.0.0.1:18448
export OVG_SURVEY_RELAY_BINDING=gis-ci
export OVG_SURVEY_RELAY_SIGNING_KEY_FILE="$scratch/signing-key"
export OVG_SURVEY_RELAY_CA_FILE="$scratch/ca.crt"
export CARGO_TARGET_DIR="$RUNNER_TEMP/ovf-survey-relay-target"

test "$(relay_sql -c 'SELECT count(id) FROM house_numbering.assignment_outbox')" = "$events"
if relay_sql -c 'SELECT assignee_actor_id FROM house_numbering.assignments LIMIT 1' >/dev/null 2>&1; then
    echo 'Relay role could read assignment data' >&2
    exit 1
fi

(
    cd "$framework"
    cargo build --locked -p ovf-engine -p ovf-server --bin ovf-cli --bin ovf-server
)
framework_db="postgres://ovf_survey_relay_ci:$framework_password@127.0.0.1:54330/ovf_survey_relay"
DATABASE_URL="$framework_db" "$CARGO_TARGET_DIR/debug/ovf-cli" migrate

export OVF_ECOSYSTEM_SOURCES
OVF_ECOSYSTEM_SOURCES="$(jq -cn --arg t "$tenant" --arg o "$org" \
    --arg s "$(cat "$scratch/signing-key")" \
    '[{id:"gis-ci",tenant_id:$t,source:"gis",source_tenant_id:$o,signing_secret:$s}]')"

openssl req -x509 -nodes -newkey rsa:2048 -days 1 -subj '/CN=OpenViet relay fixture CA' \
    -addext 'basicConstraints=critical,CA:TRUE' -addext 'keyUsage=critical,keyCertSign,cRLSign' \
    -keyout "$scratch/ca.key" -out "$scratch/ca.crt" >/dev/null 2>&1
openssl req -new -nodes -newkey rsa:2048 -subj '/CN=127.0.0.1' \
    -keyout "$scratch/tls.key" -out "$scratch/tls.csr" >/dev/null 2>&1
printf '%s\n' 'basicConstraints=critical,CA:FALSE' 'keyUsage=critical,digitalSignature,keyEncipherment' \
    'extendedKeyUsage=serverAuth' 'subjectAltName=IP:127.0.0.1' > "$scratch/tls-ext"
openssl x509 -req -in "$scratch/tls.csr" -CA "$scratch/ca.crt" -CAkey "$scratch/ca.key" \
    -CAcreateserial -days 1 -extfile "$scratch/tls-ext" -out "$scratch/tls.crt" >/dev/null 2>&1

(
    cd "$framework"
    DATABASE_URL="$framework_db" OVF_AUTH_SECRET="$auth_key" OVF_ENV=development         OVF_BIND_ADDR=127.0.0.1:18449 exec "$CARGO_TARGET_DIR/debug/ovf-server"
) >"$scratch/framework.log" 2>&1 &
framework_pid=$!
proxy_pid=''
trap 'kill "$framework_pid" "${proxy_pid:-$framework_pid}" 2>/dev/null || true' EXIT

node --input-type=module - "$scratch" <<'JS' &
import {readFileSync} from 'node:fs';
import {request} from 'node:http';
import {createServer} from 'node:https';
const directory = process.argv[2];
createServer({
  key: readFileSync(directory + '/tls.key'),
  cert: readFileSync(directory + '/tls.crt'),
}, (incoming, outgoing) => {
  const upstream = request({
    host: '127.0.0.1', port: 18449, path: incoming.url,
    method: incoming.method, headers: incoming.headers,
  }, response => {
    outgoing.writeHead(response.statusCode, response.headers);
    response.pipe(outgoing);
  });
  upstream.on('error', () => { outgoing.writeHead(502).end(); });
  incoming.pipe(upstream);
}).listen(18448, '127.0.0.1');
JS
proxy_pid=$!

wait_for_receiver() {
    for _ in $(seq 1 45); do
        if curl --silent --fail --cacert "$scratch/ca.crt" \
            "$OVG_SURVEY_RELAY_FRAMEWORK_ORIGIN/api/health" >/dev/null; then
            return
        fi
        sleep 1
    done
    echo 'The isolated Framework HTTPS fixture did not become ready' >&2
    exit 1
}
phase='Framework HTTPS health'
wait_for_receiver

receipt_count() {
    database ovf_survey_relay -c "SELECT count(*) FROM ovf.platform_record WHERE kind='ecosystem_event'"
}

phase='rejecting an incorrect binding'
if OVG_SURVEY_RELAY_BINDING=other-binding "$ops" survey-assignment-relay >/dev/null 2>&1; then
    echo 'The relay accepted a binding outside its database enrollment' >&2
    exit 1
fi

phase='invalid signature and durable retry'
signature_summary="$(OVG_SURVEY_RELAY_SIGNING_KEY_FILE="$scratch/wrong-key" "$ops" survey-assignment-relay)"
printf 'Invalid signature relay summary: %s\n' "$signature_summary"
jq -e --argjson n "$events" '.received == 0 and .retry_scheduled == $n' <<<"$signature_summary" >/dev/null
test "$(receipt_count)" = 0
gis -c 'SELECT last_http_status, count(*) FROM house_numbering.assignment_relay_delivery GROUP BY last_http_status'
test "$(gis -c "SELECT count(*) FROM house_numbering.assignment_relay_delivery
    WHERE received_at IS NULL AND attempts=1 AND last_http_status=401
      AND next_attempt_at > statement_timestamp()")" = "$events"

phase='concurrent delivery of eligible records'
# Advance the due time in this disposable database instead of waiting for steady-state backoff.
gis -c 'UPDATE house_numbering.assignment_relay_delivery SET next_attempt_at=now()'
"$ops" survey-assignment-relay > "$scratch/worker-a" &
worker_a=$!
"$ops" survey-assignment-relay > "$scratch/worker-b" &
worker_b=$!
wait "$worker_a"
wait "$worker_b"
cat "$scratch/worker-a" "$scratch/worker-b"
test "$(receipt_count)" = "$events"
test "$(gis -c "SELECT count(*) FROM house_numbering.assignment_relay_delivery
    WHERE received_at IS NOT NULL AND attempts=2 AND last_http_status=201")" = "$events"
test "$(database ovf_survey_relay -c "SELECT count(*) FROM ovf.platform_record
    WHERE kind='ecosystem_event' AND tenant_id='$tenant'::uuid AND scope='gis-ci'
      AND payload->>'source_tenant_id'='$org' AND payload->>'kind'='survey_assigned'
      AND NOT (payload ?| array['project_id','assignee_actor_id','address','geometry'])")" = "$events"

phase='replaying after a simulated lost local receipt'
# Model a crash after the remote commit and before GIS saved the acknowledgement.
gis -c 'WITH one AS (
    SELECT event_id FROM house_numbering.assignment_relay_delivery ORDER BY event_id LIMIT 1
) UPDATE house_numbering.assignment_relay_delivery d
    SET received_at=NULL, next_attempt_at=now()
    FROM one WHERE d.event_id=one.event_id'
"$ops" survey-assignment-relay |
    jq -e '.received == 1 and .retry_scheduled == 0 and .lease_lost == 0' >/dev/null
test "$(receipt_count)" = "$events"
test "$(gis -c "SELECT count(*) FROM house_numbering.assignment_relay_delivery
    WHERE received_at IS NOT NULL AND attempts=3 AND last_http_status=200")" = 1

if [[ -n "$completion_event" ]]; then
    completion_receipts() {
        database ovf_survey_relay -c "SELECT count(*) FROM ovf.platform_record
            WHERE kind='ecosystem_event' AND payload->>'kind'='survey_completed'"
    }

    assert_unclaimed_completion() {
        test "$(receipt_count)" = "$events"
        test "$(completion_receipts)" = 0
        test "$(gis -c "SELECT count(*) FROM house_numbering.assignment_relay_delivery
            WHERE event_id='$completion_event'::uuid")" = 0
    }

    phase='completion database opt-in is required'
    test "$(relay_sql -c "SELECT count(id) FROM house_numbering.assignment_outbox
        WHERE kind='survey_completed'")" = 0
    OPENVIETGIS_ENVIRONMENT=qa OVG_SURVEY_RELAY_COMPLETION_CANDIDATE=1 \
        "$ops" survey-assignment-relay | jq -e '.received == 0 and .retry_scheduled == 0' >/dev/null
    assert_unclaimed_completion

    phase='completion worker and QA environment opt-in are required'
    gis -c "UPDATE house_numbering.assignment_relay_bindings SET allow_completion=true WHERE binding_id='gis-ci'"
    test "$(relay_sql -c "SELECT count(id) FROM house_numbering.assignment_outbox
        WHERE kind='survey_completed'")" = 1
    OPENVIETGIS_ENVIRONMENT=qa \
        env -u OVG_SURVEY_RELAY_COMPLETION_CANDIDATE "$ops" survey-assignment-relay |
        jq -e '.received == 0 and .retry_scheduled == 0' >/dev/null
    assert_unclaimed_completion
    OPENVIETGIS_ENVIRONMENT=production OVG_SURVEY_RELAY_COMPLETION_CANDIDATE=1 \
        "$ops" survey-assignment-relay | jq -e '.received == 0 and .retry_scheduled == 0' >/dev/null
    assert_unclaimed_completion

    phase='recording the opted-in completion'
    send_completion() {
        OPENVIETGIS_ENVIRONMENT=qa OVG_SURVEY_RELAY_COMPLETION_CANDIDATE=1 \
            "$ops" survey-assignment-relay |
            jq -e '.received == 1 and .retry_scheduled == 0 and .lease_lost == 0' >/dev/null
    }
    send_completion
    test "$(gis -c "SELECT attempts||':'||last_http_status FROM house_numbering.assignment_relay_delivery
        WHERE event_id='$completion_event'::uuid AND received_at IS NOT NULL")" = 1:201
    test "$(receipt_count)" = "$((events + 1))"
    test "$(completion_receipts)" = 1
    test "$(database ovf_survey_relay -c "SELECT count(*) FROM ovf.platform_record
        WHERE kind='ecosystem_event' AND tenant_id='$tenant'::uuid AND scope='gis-ci'
          AND payload->>'id'='$completion_event' AND payload->>'source_tenant_id'='$org'
          AND payload->>'resource_id'='$assignment' AND payload->>'kind'='survey_completed'
          AND payload->'version'='1'::jsonb AND payload->'resource_version'='4'::jsonb
          AND (payload->>'occurred_at')::timestamptz IS NOT NULL
          AND (SELECT count(*) FROM jsonb_object_keys(payload))=7")" = 1

    phase='replaying completion after repeated lost acknowledgements'
    for attempt in 2 3; do
        gis -c "UPDATE house_numbering.assignment_relay_delivery SET received_at=NULL, next_attempt_at=now()
            WHERE event_id='$completion_event'::uuid"
        send_completion
        test "$(gis -c "SELECT attempts||':'||last_http_status FROM house_numbering.assignment_relay_delivery
            WHERE event_id='$completion_event'::uuid AND received_at IS NOT NULL")" = "$attempt:200"
        test "$(receipt_count)" = "$((events + 1))"
        test "$(completion_receipts)" = 1
    done
    echo 'GIS survey_completed verified with opt-in gates and one scoped, seven-field Framework receipt after two replays.'
fi

phase='revoking the database binding'
# Revoking enrollment hides the queue and prevents the worker from making requests.
gis -c "UPDATE house_numbering.assignment_relay_bindings SET enabled=false WHERE binding_id='gis-ci'"
test "$(relay_sql -c 'SELECT count(id) FROM house_numbering.assignment_outbox')" = 0
if "$ops" survey-assignment-relay >/dev/null 2>&1; then
    echo 'Disabled relay unexpectedly drained the queue' >&2
    exit 1
fi
echo 'GIS assignment relay verified with real Framework receipts, HTTPS, retries, replay and tenant isolation.'
