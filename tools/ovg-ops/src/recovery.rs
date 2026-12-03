//! Native `tools/recovery_authority.py`: fail-closed recovery authority comparison and
//! job quarantine. Only an independently attested *current* authority database may
//! preserve historical human access (a conservative intersection, never an import of
//! new permissions). All restored bearer secrets, service identities, invitations,
//! offline packages and incomplete job attempts are revoked/quarantined regardless.
//!
//! The SQL texts are byte copies of the Python constants (`backup_restore` ships them
//! to `psql`). CLI added for the port: `recovery-authority safe|sql`.
//!
//! UNVERIFIED: not compiled or run.
//!
//! shortcut: UUID parsing follows `uuid.UUID(str)` (urn:/uuid: prefixes, braces, hyphen
//! removal, 32 hex digits) but rejects the `int(x, 16)` extras (`_`, `0x`, spaces).

use crate::args;
use ovg_pyjson::{dumps, parse, same, J};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

pub const RECOVERY_QUARANTINED: &str = "RECOVERY_QUARANTINED";

// No credential hashes, token material, email or identity subjects leave the
// authority database. Link fingerprints include ID, issuer and subject so a
// removed/reassigned link makes the entire user's historical identity unsafe.
// Organization envelopes include the complete resource lifecycle, because
// implicit owner/admin permissions also depend on scope state.
pub const AUTHORITY_QUERY: &str = r#"
SELECT json_build_object(
  'users', COALESCE((
    SELECT json_agg(row_to_json(u) ORDER BY id) FROM (
      SELECT id::text AS id, COALESCE((
        SELECT json_agg(encode(sha256(convert_to(
          jsonb_build_array(l.id, l.issuer, l.subject)::text, 'UTF8')), 'hex')
                        ORDER BY l.id)
        FROM identity.identity_links l WHERE l.user_id = identity.users.id
      ), '[]'::json) AS links FROM identity.users WHERE status = 'active'
    ) u
  ), '[]'::json),
  'organizations', COALESCE((
    SELECT json_agg(row_to_json(o) ORDER BY id) FROM (
      SELECT id::text AS id, COALESCE((
        SELECT json_agg(jsonb_build_array(w.id, w.status) ORDER BY w.id)
        FROM workspace.workspaces w WHERE w.organization_id = org.organizations.id
      ), '[]'::json) AS workspaces, COALESCE((
        SELECT json_agg(jsonb_build_array(p.id, p.workspace_id, p.status) ORDER BY p.id)
        FROM workspace.projects p WHERE p.organization_id = org.organizations.id
      ), '[]'::json) AS projects FROM org.organizations WHERE status = 'active'
    ) o
  ), '[]'::json),
  'memberships', COALESCE((
    SELECT json_agg(row_to_json(m) ORDER BY id) FROM (
      SELECT id::text AS id, user_id::text, organization_id::text, role,
        COALESCE((
          SELECT json_agg(
            jsonb_build_array(g.id, g.scope_kind, g.workspace_id, g.project_id, g.role)
            ORDER BY g.id
          ) FROM org.resource_grants g
          WHERE g.membership_id = org.organization_memberships.id
            AND g.organization_id = org.organization_memberships.organization_id
            AND g.subject_kind = 'membership' AND g.revoked_at IS NULL
        ), '[]'::json) AS grants
      FROM org.organization_memberships WHERE status = 'active' AND revoked_at IS NULL
    ) m
  ), '[]'::json)
);
"#;

// Hash the complete policy envelope, not just organization-level grants.
// A changed fine-grained rule, group or scoped membership must never be
// restored as historical authority. Scope values remain inside PostgreSQL.
pub const GIS_AUTHORITY_QUERY: &str = r#"
SELECT encode(sha256(convert_to(COALESCE(string_agg(
  encode(sha256(convert_to(jsonb_build_array(kind, row_data)::text, 'UTF8')), 'hex'),
  '' ORDER BY kind, row_data::text), ''), 'UTF8')), 'hex')
FROM (
  SELECT 'scoped' AS kind, to_jsonb(s) AS row_data FROM gis_access.scoped_members s
  UNION ALL SELECT 'group', to_jsonb(g) FROM gis_access.groups g
  UNION ALL SELECT 'group_member', to_jsonb(m) FROM gis_access.group_members m
  UNION ALL SELECT 'rule', to_jsonb(r) FROM gis_access.rules r
) policy;
"#;

pub const QUARANTINE_REPORT_QUERY: &str = r#"
SELECT json_build_object(
  'active_users', (SELECT count(*) FROM identity.users WHERE status='active'),
  'active_memberships', (SELECT count(*) FROM org.organization_memberships WHERE status='active'),
  'active_grants', (SELECT count(*) FROM org.resource_grants WHERE revoked_at IS NULL),
  'unrevoked_sessions', (SELECT count(*) FROM identity.web_sessions WHERE revoked_at IS NULL),
  'unrevoked_service_credentials', (SELECT count(*) FROM org.service_credentials WHERE revoked_at IS NULL),
  'active_service_principals', (SELECT count(*) FROM org.service_principals WHERE status='active'),
  'pending_invitations', (SELECT count(*) FROM org.invitations WHERE status='pending'),
  'unrevoked_offline_packages', (SELECT count(*) FROM field.offline_packages WHERE revoked_at IS NULL),
  'processing_jobs_quarantined', (SELECT count(*) FROM processing.jobs
    WHERE error_code='RECOVERY_QUARANTINED'),
  'transfer_jobs_quarantined', (SELECT count(*) FROM transfers.jobs
    WHERE error_code='RECOVERY_QUARANTINED'),
  'transfer_attempts_quarantined', (SELECT count(*) FROM transfers.job_attempts
    WHERE error_code='RECOVERY_QUARANTINED')
);
"#;

const RECONCILIATION_TEMPLATE: &str = r#"
BEGIN;
SET LOCAL row_security = off;
-- Enforce a one-way quarantine of restored bearer and machine authority.
UPDATE identity.web_sessions SET revoked_at=now() WHERE revoked_at IS NULL;
UPDATE org.service_credentials SET revoked_at=now() WHERE revoked_at IS NULL;
UPDATE org.service_principals SET status='revoked', revoked_at=now()
  WHERE status='active';
UPDATE org.invitations SET status='revoked', revoked_at=now() WHERE status='pending';
UPDATE field.offline_packages SET revoked_at=now() WHERE revoked_at IS NULL;
UPDATE org.resource_grants SET revoked_at=now()
  WHERE revoked_at IS NULL AND (
    subject_kind <> 'membership' OR NOT (membership_id=ANY({member_ids}))
  );
UPDATE org.organization_memberships SET status='revoked', revoked_at=now()
  WHERE status='active' AND NOT (id=ANY({member_ids}));
UPDATE identity.users SET status='disabled', updated_at=now()
  WHERE status='active' AND NOT (id=ANY({user_ids}));
-- Close incomplete/non-successful processing jobs; retry must not resurrect
-- these IDs after access is re-established. Published successes stay intact.
UPDATE processing.jobs SET status='cancelled', error_code='{quarantined}',
  error_message='Restored historical job; submit a newly authorized operation.',
  updated_at=now(), completed_at=COALESCE(completed_at,now())
  WHERE status <> 'succeeded';
UPDATE transfers.jobs SET status='denied', error_code='{quarantined}',
  error_message='Restored historical job; submit a newly authorized operation.',
  updated_at=now(), completed_at=COALESCE(completed_at,now())
  WHERE status NOT IN ('succeeded','failed','denied','cancelled');
UPDATE transfers.job_attempts SET status='denied', error_code='{quarantined}',
  error_message='Restored interrupted attempt; not resumable.',
  finished_at=now() WHERE finished_at IS NULL;
-- Assert invariants before COMMIT, not after exposing data.
DO $recovery$
BEGIN
  IF EXISTS (SELECT 1 FROM identity.web_sessions WHERE revoked_at IS NULL)
     OR EXISTS (SELECT 1 FROM org.service_credentials WHERE revoked_at IS NULL)
     OR EXISTS (SELECT 1 FROM org.service_principals WHERE status='active')
     OR EXISTS (SELECT 1 FROM org.invitations WHERE status='pending')
     OR EXISTS (SELECT 1 FROM field.offline_packages WHERE revoked_at IS NULL)
     OR EXISTS (SELECT 1 FROM org.resource_grants WHERE revoked_at IS NULL
          AND (subject_kind<>'membership' OR NOT (membership_id=ANY({member_ids}))))
     OR EXISTS (SELECT 1 FROM org.organization_memberships WHERE status='active'
          AND NOT (id=ANY({member_ids})))
     OR EXISTS (SELECT 1 FROM identity.users WHERE status='active'
          AND NOT (id=ANY({user_ids})))
     OR EXISTS (SELECT 1 FROM processing.jobs WHERE status<>'succeeded'
          AND (status<>'cancelled' OR error_code IS DISTINCT FROM '{quarantined}'))
     OR EXISTS (SELECT 1 FROM transfers.jobs
          WHERE status NOT IN ('succeeded','failed','denied','cancelled'))
     OR EXISTS (SELECT 1 FROM transfers.job_attempts WHERE finished_at IS NULL)
  THEN RAISE EXCEPTION 'Recovery reconciliation invariant failed';
  END IF;
END
$recovery$;
COMMIT;
"#;

/// `str(uuid.UUID(text))`: canonical lowercase hyphenated form.
pub fn uuid_canonical(text: &str) -> Result<String, String> {
    let stripped = text.replace("urn:", "").replace("uuid:", "");
    let digits: String = stripped
        .trim_matches(|c| c == '{' || c == '}')
        .replace('-', "");
    if digits.chars().count() != 32 {
        return Err("badly formed hexadecimal UUID string".to_owned());
    }
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "invalid literal for int() with base 16: '{digits}'"
        ));
    }
    let d = digits.to_ascii_lowercase();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &d[0..8],
        &d[8..12],
        &d[12..16],
        &d[16..20],
        &d[20..32]
    ))
}

fn indexed<'a>(snapshot: &'a J, kind: &str) -> Result<BTreeMap<String, &'a J>, String> {
    let rows = snapshot
        .get(kind)
        .and_then(J::as_array)
        .ok_or_else(|| format!("authority snapshot missing '{kind}'"))?;
    let mut result = BTreeMap::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(J::as_str)
            .ok_or("authority row without string id")?;
        if result.insert(uuid_canonical(id)?, row).is_some() {
            return Err("Duplicate authority identifier".to_owned());
        }
    }
    Ok(result)
}

fn row_field<'a>(row: &'a J, name: &str) -> Result<&'a J, String> {
    row.get(name)
        .ok_or_else(|| format!("authority row missing '{name}'"))
}

/// Only unchanged human identity and membership envelopes. A missing, changed, revoked
/// or newly added scope, permission or identity link never restores access to that
/// historical membership. No current source means no retained authority.
pub fn safe_human_authority(
    restored: &J,
    current: Option<&J>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let Some(current) = current else {
        return Ok((vec![], vec![]));
    };
    // A differing or missing fine-grained policy fingerprint means the historical
    // permission graph cannot be proven safe: quarantine all human authority.
    // Python `dict.get`: a missing member and an explicit null are the same policy.
    let policy = |snapshot: &J| snapshot.get("gis_access").cloned().unwrap_or(J::Null);
    if !same(&policy(restored), &policy(current)) {
        return Ok((vec![], vec![]));
    }
    let unchanged = |old: &J, new: Option<&&J>| new.is_some_and(|n| same(n, old));
    let (old_users, new_users) = (indexed(restored, "users")?, indexed(current, "users")?);
    let (old_orgs, new_orgs) = (
        indexed(restored, "organizations")?,
        indexed(current, "organizations")?,
    );
    let (old_members, new_members) = (
        indexed(restored, "memberships")?,
        indexed(current, "memberships")?,
    );
    // Full link envelope equality also excludes a user with a removed link.
    let mut users = Vec::new();
    for (key, row) in &old_users {
        if row_field(row, "links")?.truthy() && unchanged(row, new_users.get(key)) {
            users.push(key.clone());
        }
    }
    let orgs: BTreeSet<&String> = old_orgs
        .iter()
        .filter(|(key, row)| unchanged(row, new_orgs.get(*key)))
        .map(|(key, _)| key)
        .collect();
    let mut members = Vec::new();
    for (key, row) in &old_members {
        if !unchanged(row, new_members.get(key)) {
            continue;
        }
        let user_ok = row_field(row, "user_id")?
            .as_str()
            .is_some_and(|u| users.iter().any(|x| x == u));
        let org_ok = row_field(row, "organization_id")?
            .as_str()
            .is_some_and(|o| orgs.iter().any(|x| x.as_str() == o));
        if user_ok && org_ok {
            members.push(key.clone());
        }
    }
    Ok((users, members))
}

fn uuid_array(ids: &[String]) -> Result<String, String> {
    // Strict UUID parsing protects interpolation. No user-supplied SQL.
    let items: Vec<String> = ids
        .iter()
        .map(|x| uuid_canonical(x).map(|u| format!("'{u}'")))
        .collect::<Result<_, _>>()?;
    Ok(format!("ARRAY[{}]::uuid[]", items.join(",")))
}

/// One transaction for a freshly restored, runtime-disconnected database.
pub fn reconciliation_sql(users: &[String], members: &[String]) -> Result<String, String> {
    let user_ids = uuid_array(users)?;
    let member_ids = uuid_array(members)?;
    Ok(RECONCILIATION_TEMPLATE
        .replace("{member_ids}", &member_ids)
        .replace("{user_ids}", &user_ids)
        .replace("{quarantined}", RECOVERY_QUARANTINED))
}

const USAGE: &str = "usage: ovg-ops recovery-authority safe --restored FILE [--current FILE]\n       ovg-ops recovery-authority sql [--users ID,ID] [--members ID,ID]";

fn load(path: &str) -> Result<J, String> {
    let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    parse(&String::from_utf8(bytes).map_err(|e| e.to_string())?)
}

fn ids(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["restored", "current", "users", "members"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("{USAGE}\nerror: {error}");
            return 2;
        }
    };
    let outcome = match parsed.positional.first().map(String::as_str) {
        Some("safe") => (|| -> Result<String, String> {
            let restored = load(parsed.req("restored")?)?;
            let current = parsed.opt("current").map(load).transpose()?;
            let (users, members) = safe_human_authority(&restored, current.as_ref())?;
            let strings = |v: Vec<String>| J::Arr(v.iter().map(|s| J::s(s)).collect());
            Ok(format!(
                "{}\n",
                dumps(&J::obj(vec![
                    ("users", strings(users)),
                    ("members", strings(members))
                ]))
            ))
        })(),
        Some("sql") => reconciliation_sql(&ids(parsed.opt("users")), &ids(parsed.opt("members"))),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    match outcome {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> String {
        format!("00000000-0000-0000-0000-{n:012x}")
    }

    /// Parametrised baseline world: each field is one mutation the Python tests applied
    /// to a deep copy of the baseline.
    struct W {
        users: usize,
        members: usize,
        extra: bool,
        dup_user: bool,
        links2: &'static str,
        role2: &'static str,
        grants2: String,
        proj_ws: String,
        proj_status: &'static str,
        gis: Option<&'static str>,
    }

    impl W {
        fn base() -> W {
            W {
                users: 2,
                members: 2,
                extra: false,
                dup_user: false,
                links2: "[\"b\"]",
                role2: "member",
                grants2: format!(
                    "[[\"{}\", \"project\", null, \"{}\", \"editor\"]]",
                    id(10),
                    id(7)
                ),
                proj_ws: "null".to_owned(),
                proj_status: "active",
                gis: None,
            }
        }

        fn json(&self) -> J {
            let mut users = vec![format!("{{\"id\": \"{}\", \"links\": [\"a\"]}}", id(1))];
            if self.users >= 2 {
                users.push(format!(
                    "{{\"id\": \"{}\", \"links\": {}}}",
                    id(2),
                    self.links2
                ));
            }
            if self.extra {
                users.push(format!("{{\"id\": \"{}\", \"links\": [\"new\"]}}", id(12)));
            }
            if self.dup_user {
                users.push(users[0].clone());
            }
            let mut members = vec![format!(
                "{{\"id\": \"{}\", \"user_id\": \"{}\", \"organization_id\": \"{}\", \"role\": \"owner\", \"grants\": []}}",
                id(8), id(1), id(3)
            )];
            if self.members >= 2 {
                members.push(format!(
                    "{{\"id\": \"{}\", \"user_id\": \"{}\", \"organization_id\": \"{}\", \"role\": \"{}\", \"grants\": {}}}",
                    id(9), id(2), id(6), self.role2, self.grants2
                ));
            }
            if self.extra {
                members.push(format!(
                    "{{\"id\": \"{}\", \"user_id\": \"{}\", \"organization_id\": \"{}\", \"role\": \"owner\", \"grants\": []}}",
                    id(13), id(12), id(3)
                ));
            }
            let gis = self
                .gis
                .map_or(String::new(), |g| format!(", \"gis_access\": \"{g}\""));
            parse(&format!(
                "{{\"users\": [{}], \"organizations\": [\
                 {{\"id\": \"{}\", \"workspaces\": [[\"{}\", \"active\"]], \"projects\": [[\"{}\", \"{}\", \"active\"]]}}, \
                 {{\"id\": \"{}\", \"workspaces\": [], \"projects\": [[\"{}\", {}, \"{}\"]]}}], \
                 \"memberships\": [{}]{gis}}}",
                users.join(", "),
                id(3), id(4), id(5), id(4),
                id(6), id(7), self.proj_ws, self.proj_status,
                members.join(", ")
            ))
            .expect("fixture json")
        }
    }

    fn safe(restored: &W, current: &W) -> (Vec<String>, Vec<String>) {
        safe_human_authority(&restored.json(), Some(&current.json())).unwrap()
    }

    #[test]
    fn default_is_deny_all() {
        assert_eq!(
            safe_human_authority(&W::base().json(), None).unwrap(),
            (vec![], vec![])
        );
        let sql = reconciliation_sql(&[], &[]).unwrap();
        for needle in [
            "ARRAY[]::uuid[]",
            "UPDATE identity.web_sessions SET revoked_at=now()",
            "UPDATE org.service_credentials SET revoked_at=now()",
            "UPDATE org.invitations SET status='revoked'",
            "UPDATE field.offline_packages SET revoked_at=now()",
            "RECOVERY_QUARANTINED",
            "RAISE EXCEPTION 'Recovery reconciliation invariant failed'",
        ] {
            assert!(sql.contains(needle), "{needle}");
        }
        assert!(sql.starts_with("\nBEGIN;\n") && sql.ends_with("COMMIT;\n"));
    }

    #[test]
    fn only_unchanged_human_authority_retained() {
        let (users, members) = safe(&W::base(), &W::base());
        assert_eq!(users, vec![id(1), id(2)]);
        assert_eq!(members, vec![id(8), id(9)]);
    }

    #[test]
    fn changed_or_revoked_scope_does_not_preserve_access() {
        let two_grants = format!(
            "[[\"{}\", \"project\", null, \"{}\", \"editor\"], [\"{}\", \"organization\", null, null, \"manager\"]]",
            id(10), id(7), id(11)
        );
        let mutations = [
            W {
                members: 1,
                ..W::base()
            },
            W {
                role2: "guest",
                ..W::base()
            },
            W {
                grants2: "[]".to_owned(),
                ..W::base()
            },
            W {
                grants2: two_grants,
                ..W::base()
            },
            W {
                proj_status: "archived",
                ..W::base()
            },
            W {
                proj_ws: format!("\"{}\"", id(4)),
                ..W::base()
            },
        ];
        for current in &mutations {
            let (users, members) = safe(&W::base(), current);
            assert_eq!(users, vec![id(1), id(2)]);
            assert_eq!(members, vec![id(8)]);
        }
    }

    #[test]
    fn missing_or_changed_identity_denied() {
        for current in [
            W {
                users: 1,
                ..W::base()
            },
            W {
                links2: "[]",
                ..W::base()
            },
            W {
                links2: "[\"new\"]",
                ..W::base()
            },
        ] {
            let (users, members) = safe(&W::base(), &current);
            assert_eq!(users, vec![id(1)]);
            assert_eq!(members, vec![id(8)]);
        }
    }

    #[test]
    fn current_only_grant_or_user_not_imported() {
        let current = W {
            extra: true,
            ..W::base()
        };
        assert_eq!(
            safe(&W::base(), &current),
            (vec![id(1), id(2)], vec![id(8), id(9)])
        );
    }

    #[test]
    fn changed_or_missing_gis_policy_quarantines_all() {
        let historical = W {
            gis: Some("old-policy"),
            ..W::base()
        };
        for current_policy in [None, Some("changed-policy")] {
            let current = W {
                gis: current_policy,
                ..W::base()
            };
            assert_eq!(safe(&historical, &current), (vec![], vec![]));
            assert_eq!(safe(&current, &historical), (vec![], vec![]));
        }
        assert_eq!(
            safe(
                &historical,
                &W {
                    gis: Some("old-policy"),
                    ..W::base()
                }
            ),
            (vec![id(1), id(2)], vec![id(8), id(9)])
        );
    }

    #[test]
    fn duplicate_invalid_ids_fail_closed() {
        let current = W {
            dup_user: true,
            ..W::base()
        };
        let error = safe_human_authority(&W::base().json(), Some(&current.json())).unwrap_err();
        assert!(error.contains("Duplicate authority"));
        assert!(
            reconciliation_sql(&["'; DELETE FROM identity.users; --".to_owned()], &[]).is_err()
        );
    }

    #[test]
    fn uuid_forms_normalise_like_python() {
        let canonical = id(255);
        assert_eq!(
            uuid_canonical(&canonical.to_uppercase()).unwrap(),
            canonical
        );
        assert_eq!(
            uuid_canonical(&format!("{{{canonical}}}")).unwrap(),
            canonical
        );
        assert_eq!(
            uuid_canonical(&format!("urn:uuid:{canonical}")).unwrap(),
            canonical
        );
        assert!(uuid_canonical("abc").is_err());
    }
}
