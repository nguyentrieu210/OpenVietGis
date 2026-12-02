//! SPEC 085 native SQL migration runner: the Rust replacement candidate for the
//! Alembic runner in `apps/api/migrations` (UNVERIFIED: not compiled or run yet).
//!
//! Compatibility contract with Alembic (so an existing database continues from
//! its current revision and `alembic` can still take over):
//! - the version table keeps Alembic's layout (`version_num VARCHAR(32)` primary
//!   key `<table>_pkc`) and the same head-set semantics, including merge and
//!   branch revisions (several rows while branches are open);
//! - one transaction for the whole run (Alembic's default
//!   `transaction_per_migration = false`); any failing statement rolls back
//!   every revision and the version rows together;
//! - revision IDs, `down_revision` ancestry and the upgrade/downgrade pairs are
//!   preserved one-to-one from the Python history. Each revision is the files
//!   `<stem>.up.sql` and `<stem>.down.sql`, with a `-- revision:` header
//!   (`-- down_revision:` on the up file, comma separated for merges).
//!
//! Safety: SQL files are pinned by SHA-256 in `revisions.lock.json`, unknown
//! database revisions are refused, and writes need an explicit `apply`.

pub mod modules;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, PgConnection, Row};

pub const DEFAULT_VERSION_TABLE: &str = "alembic_version";
pub const LOCK_FILE: &str = "revisions.lock.json";
/// Alembic's `version_num` column width.
pub const MAX_REVISION_ID_LEN: usize = 32;
const MAX_SQL_BYTES: u64 = 4 * 1024 * 1024;
const RUNTIME_ROLE: &str = "openvietgis_runtime";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationError(String);

impl MigrationError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MigrationError {}

impl From<sqlx::Error> for MigrationError {
    fn from(error: sqlx::Error) -> Self {
        Self::new(format!("database error: {error}"))
    }
}

pub type Result<T> = std::result::Result<T, MigrationError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
}

/// Where a run should end (Alembic's `head`, `heads`, `base` or a revision ID).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Head,
    Heads,
    Base,
    Revision(String),
}

impl Target {
    pub fn parse(text: &str) -> Self {
        match text {
            "head" => Self::Head,
            "heads" => Self::Heads,
            "base" => Self::Base,
            other => Self::Revision(other.to_owned()),
        }
    }
}

/// One revision: Alembic `upgrade()` as `up_sql`, `downgrade()` as `down_sql`.
#[derive(Clone, Debug)]
pub struct Revision {
    /// File stem; breaks ties between independent branches deterministically.
    pub stem: String,
    pub id: String,
    pub down: Vec<String>,
    pub up_sql: String,
    pub down_sql: String,
    pub up_sha256: String,
    pub down_sha256: String,
}

/// CRLF-normalised so checksums do not depend on Git's line-ending conversion.
pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub fn sha256_hex(text: &str) -> String {
    format!("{:x}", Sha256::digest(normalize(text).as_bytes()))
}

fn header_value(sql: &str, key: &str) -> Option<String> {
    let prefix = format!("-- {key}:");
    for line in sql.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with("--") {
            return None;
        }
        if let Some(rest) = line.strip_prefix(&prefix) {
            return Some(rest.trim().to_owned());
        }
    }
    None
}

fn validate_id(id: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id.len() <= MAX_REVISION_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(MigrationError::new(format!(
            "revision id {id:?} must be 1-{MAX_REVISION_ID_LEN} chars of [a-z0-9_]"
        )))
    }
}

/// A migration must not end the surrounding transaction or use psql meta commands.
fn check_script(id: &str, sql: &str) -> Result<()> {
    // An unfinished draft from tools/alembic_to_sql.mjs must never run.
    if sql.contains("TODO(flagged)") || sql.contains("{{TODO:") {
        return Err(MigrationError::new(format!(
            "revision {id}: unfinished converter draft (TODO marker)"
        )));
    }
    let statements = leading_words(sql).map_err(|why| {
        MigrationError::new(format!("revision {id}: cannot scan the script: {why}"))
    })?;
    for words in &statements {
        let at = |i: usize| words.get(i).map(String::as_str);
        let bad = match at(0) {
            Some(
                "COMMIT" | "ROLLBACK" | "END" | "ABORT" | "BEGIN" | "START" | "SAVEPOINT"
                | "RELEASE",
            ) => true,
            Some("PREPARE") => at(1) == Some("TRANSACTION"),
            Some("SET") => {
                at(1) == Some("TRANSACTION")
                    || (at(1) == Some("SESSION") && at(2) == Some("CHARACTERISTICS"))
            }
            _ => false,
        };
        if bad {
            return Err(MigrationError::new(format!(
                "revision {id}: transaction control is not allowed in a migration (the runner owns the transaction)"
            )));
        }
    }
    Ok(())
}

/// The first (up to three) upper-cased words of every TOP-LEVEL statement of `sql`.
/// Statements end at a semicolon that is not inside a single-quoted string (plain or
/// `E''`), a double-quoted identifier, a dollar-quoted body, a `--` comment or a nested
/// `/* */` comment. A backslash outside quotes and comments is a psql meta command
/// (never valid server SQL) and is refused, as is anything left unterminated.
/// Quoted things count as one placeholder word so they can never look like a keyword.
/// Limit: `CREATE FUNCTION ... BEGIN ATOMIC ...; END` splits inside the body and is
/// refused (fail closed); write such bodies as dollar-quoted PL/pgSQL.
fn leading_words(sql: &str) -> std::result::Result<Vec<Vec<String>>, String> {
    fn ident(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
    }
    fn finish(word: &mut String, words: &mut Vec<String>) {
        if !word.is_empty() {
            if words.len() < 3 {
                words.push(std::mem::take(word));
            } else {
                word.clear();
            }
        }
    }
    fn placeholder(word: &mut String, words: &mut Vec<String>) {
        finish(word, words);
        if words.len() < 3 {
            words.push("?".to_owned());
        }
    }
    let b = sql.as_bytes();
    let n = b.len();
    let mut statements = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\r' | b'\n' | 0x0c => {
                finish(&mut word, &mut words);
                i += 1;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                finish(&mut word, &mut words);
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                finish(&mut word, &mut words);
                let mut depth = 1_usize;
                i += 2;
                while depth > 0 {
                    if i + 1 >= n {
                        return Err("unterminated /* comment".into());
                    }
                    if b[i] == b'/' && b[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            b'\'' => {
                // E'...' honours backslash escapes; a plain string does not.
                let escape = i > 0
                    && matches!(b[i - 1], b'e' | b'E')
                    && (i < 2 || !ident(b[i - 2]) && b[i - 2] != b'$');
                word.clear();
                if words.len() < 3 {
                    words.push("?".to_owned());
                }
                i += 1;
                loop {
                    if i >= n {
                        return Err("unterminated string literal".into());
                    }
                    if escape && b[i] == b'\\' {
                        i += 2;
                    } else if b[i] == b'\'' {
                        if b.get(i + 1) == Some(&b'\'') {
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'"' => {
                placeholder(&mut word, &mut words);
                i += 1;
                loop {
                    if i >= n {
                        return Err("unterminated quoted identifier".into());
                    }
                    if b[i] == b'"' {
                        if b.get(i + 1) == Some(&b'"') {
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'$' if i == 0 || !ident(b[i - 1]) => {
                // Dollar quote: $$ or $tag$ (a tag cannot start with a digit).
                let mut j = i + 1;
                while j < n && ident(b[j]) && !(j == i + 1 && b[j].is_ascii_digit()) {
                    j += 1;
                }
                if j < n && b[j] == b'$' {
                    let tag = &sql[i..=j];
                    placeholder(&mut word, &mut words);
                    match sql[j + 1..].find(tag) {
                        Some(offset) => i = j + 1 + offset + tag.len(),
                        None => return Err("unterminated dollar-quoted body".into()),
                    }
                } else {
                    placeholder(&mut word, &mut words);
                    i += 1;
                }
            }
            b';' => {
                finish(&mut word, &mut words);
                if !words.is_empty() {
                    statements.push(std::mem::take(&mut words));
                }
                i += 1;
            }
            b'\\' => return Err("backslash outside a quoted string (psql meta command)".into()),
            _ if ident(c) || c == b'$' => {
                word.push(char::from(c.to_ascii_uppercase()));
                i += 1;
            }
            _ => {
                placeholder(&mut word, &mut words);
                i += 1;
            }
        }
    }
    finish(&mut word, &mut words);
    if !words.is_empty() {
        statements.push(words);
    }
    Ok(statements)
}

impl Revision {
    pub fn parse(stem: &str, up: &str, down: &str) -> Result<Self> {
        let up_sql = normalize(up);
        let down_sql = normalize(down);
        let id = header_value(&up_sql, "revision")
            .ok_or_else(|| MigrationError::new(format!("{stem}.up.sql lacks `-- revision:`")))?;
        validate_id(&id)?;
        if header_value(&down_sql, "revision").as_deref() != Some(id.as_str()) {
            return Err(MigrationError::new(format!(
                "{stem}.down.sql `-- revision:` must equal {id}"
            )));
        }
        let parents = header_value(&up_sql, "down_revision").ok_or_else(|| {
            MigrationError::new(format!("{stem}.up.sql lacks `-- down_revision:`"))
        })?;
        let down_ids: Vec<String> = if parents == "none" {
            Vec::new()
        } else {
            parents.split(',').map(|p| p.trim().to_owned()).collect()
        };
        check_script(&id, &up_sql)?;
        check_script(&id, &down_sql)?;
        Ok(Self {
            stem: stem.to_owned(),
            up_sha256: sha256_hex(&up_sql),
            down_sha256: sha256_hex(&down_sql),
            id,
            down: down_ids,
            up_sql,
            down_sql,
        })
    }
}

/// Planned change of the version table: which rows go, which rows appear.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub revision: String,
    pub direction: Direction,
    pub sha256: String,
    pub remove: Vec<String>,
    pub add: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub before: BTreeSet<String>,
    pub steps: Vec<Step>,
    pub after: BTreeSet<String>,
}

/// The revision DAG (Alembic's script directory).
#[derive(Debug)]
pub struct RevisionSet {
    by_id: BTreeMap<String, Revision>,
    children: BTreeMap<String, Vec<String>>,
    /// Position by file stem: Alembic's revision-map insertion order (it lists the
    /// version files sorted by name), the only tie-break its branch walk uses.
    rank: BTreeMap<String, usize>,
    /// Upgrade order from base to every head, exactly as `alembic upgrade heads`
    /// would apply it (see `walk_down`).
    order: Vec<String>,
}

impl RevisionSet {
    pub fn new(revisions: Vec<Revision>) -> Result<Self> {
        if revisions.is_empty() {
            return Err(MigrationError::new("no revisions found"));
        }
        let mut by_id = BTreeMap::new();
        for revision in revisions {
            validate_id(&revision.id)?;
            let id = revision.id.clone();
            if by_id.insert(id.clone(), revision).is_some() {
                return Err(MigrationError::new(format!("duplicate revision {id}")));
            }
        }
        let mut children: BTreeMap<String, Vec<String>> =
            by_id.keys().map(|id| (id.clone(), Vec::new())).collect();
        for revision in by_id.values() {
            let mut seen = BTreeSet::new();
            for parent in &revision.down {
                if parent == &revision.id || !by_id.contains_key(parent) || !seen.insert(parent) {
                    return Err(MigrationError::new(format!(
                        "revision {} has an unknown, repeated or self parent {parent}",
                        revision.id
                    )));
                }
                if let Some(kids) = children.get_mut(parent) {
                    kids.push(revision.id.clone());
                }
            }
        }
        // Kahn pass only proves the graph is acyclic; the applied order is `walk_down`.
        let mut indegree: BTreeMap<String, usize> = by_id
            .values()
            .map(|r| (r.id.clone(), r.down.len()))
            .collect();
        let mut ready: Vec<String> = indegree
            .iter()
            .filter(|(_, degree)| **degree == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let mut visited = 0_usize;
        while let Some(id) = ready.pop() {
            visited += 1;
            for kid in children.get(&id).into_iter().flatten() {
                if let Some(degree) = indegree.get_mut(kid) {
                    *degree -= 1;
                    if *degree == 0 {
                        ready.push(kid.clone());
                    }
                }
            }
        }
        if visited != by_id.len() {
            return Err(MigrationError::new("revision graph contains a cycle"));
        }
        let mut by_stem: Vec<(&String, &String)> =
            by_id.values().map(|r| (&r.stem, &r.id)).collect();
        by_stem.sort();
        let rank = by_stem
            .into_iter()
            .enumerate()
            .map(|(position, (_, id))| (id.clone(), position))
            .collect();
        let mut set = Self {
            by_id,
            children,
            rank,
            order: Vec::new(),
        };
        let heads: Vec<String> = set.heads().into_iter().map(str::to_owned).collect();
        let all = set.by_id.keys().cloned().collect();
        let mut order = set.walk_down(all, &heads)?;
        order.reverse();
        set.order = order;
        Ok(set)
    }

    /// Port of Alembic's `RevisionMap._topological_sort`: walks from the heads down
    /// to the roots, finishing one branch before it starts the next, and emits
    /// each revision after every revision that depends on it. Returns the
    /// DOWNGRADE order (children first); an upgrade applies it reversed. For
    /// independent branches this is what Alembic does, so a fresh database gets
    /// its branches in Alembic's order rather than an interleaved one.
    fn walk_down(&self, mut todo: BTreeSet<String>, heads: &[String]) -> Result<Vec<String>> {
        let mut current: Vec<String> = heads
            .iter()
            .filter(|id| todo.contains(*id))
            .cloned()
            .collect();
        current.sort_by_key(|id| self.rank.get(id).copied().unwrap_or(usize::MAX));
        current.dedup();
        let mut ancestors: Vec<BTreeSet<String>> = current
            .iter()
            .map(|id| self.ancestors_inclusive([id.as_str()]))
            .collect();
        let mut output = Vec::with_capacity(todo.len());
        let mut idx = 0_usize;
        // Every pass emits, drops or redirects a head; this bound only guards a logic error.
        let mut budget = 8 * (self.by_id.len() + 1) * (self.by_id.len() + 1);
        while !current.is_empty() {
            budget = budget
                .checked_sub(1)
                .ok_or_else(|| MigrationError::new("revision walk did not terminate"))?;
            let candidate = current[idx].clone();
            // Another open head still depends on this candidate: finish that branch first.
            if let Some(other) = ancestors
                .iter()
                .enumerate()
                .find(|(i, set)| *i != idx && set.contains(&candidate))
                .map(|(i, _)| i)
            {
                idx = other;
                continue;
            }
            if todo.remove(&candidate) {
                output.push(candidate.clone());
            }
            let revision = self
                .by_id
                .get(&candidate)
                .ok_or_else(|| MigrationError::new("revision vanished during walk"))?;
            let to_add: Vec<String> = revision
                .down
                .iter()
                .filter(|parent| todo.contains(*parent) && !current.contains(parent))
                .cloned()
                .collect();
            if to_add.is_empty() {
                current.remove(idx);
                ancestors.remove(idx);
                idx = idx.saturating_sub(1);
            } else if revision.down.len() == 1 {
                ancestors[idx] = self.ancestors_inclusive([to_add[0].as_str()]);
                current[idx] = to_add[0].clone();
            } else {
                for parent in to_add {
                    ancestors.push(self.ancestors_inclusive([parent.as_str()]));
                    current.push(parent);
                }
            }
        }
        if todo.is_empty() {
            Ok(output)
        } else {
            Err(MigrationError::new(
                "revision walk left unreachable revisions",
            ))
        }
    }

    /// Read every `*.up.sql` / `*.down.sql` pair in `dir`.
    pub fn load_dir(dir: &Path) -> Result<Self> {
        let io = |e: std::io::Error| MigrationError::new(format!("{}: {e}", dir.display()));
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(io)? {
            let name = entry
                .map_err(io)?
                .file_name()
                .to_string_lossy()
                .into_owned();
            if name.ends_with(".up.sql") || name.ends_with(".down.sql") {
                names.push(name);
            }
        }
        names.sort();
        let read = |name: &str| -> Result<String> {
            let path = dir.join(name);
            let size = std::fs::metadata(&path)
                .map_err(|e| MigrationError::new(format!("{name}: {e}")))?
                .len();
            if size > MAX_SQL_BYTES {
                return Err(MigrationError::new(format!("{name} exceeds 4 MiB")));
            }
            std::fs::read_to_string(&path).map_err(|e| MigrationError::new(format!("{name}: {e}")))
        };
        let mut revisions = Vec::new();
        for name in &names {
            if let Some(stem) = name.strip_suffix(".down.sql") {
                if !names.contains(&format!("{stem}.up.sql")) {
                    return Err(MigrationError::new(format!("{name} has no .up.sql")));
                }
            }
            if let Some(stem) = name.strip_suffix(".up.sql") {
                let down = format!("{stem}.down.sql");
                if !names.contains(&down) {
                    return Err(MigrationError::new(format!("{name} has no .down.sql")));
                }
                revisions.push(Revision::parse(stem, &read(name)?, &read(&down)?)?);
            }
        }
        Self::new(revisions)
    }

    pub fn get(&self, id: &str) -> Option<&Revision> {
        self.by_id.get(id)
    }

    pub fn ids_in_order(&self) -> &[String] {
        &self.order
    }

    /// Revisions nobody builds on, in id order.
    pub fn heads(&self) -> Vec<&str> {
        self.by_id
            .keys()
            .filter(|id| self.children.get(*id).is_none_or(Vec::is_empty))
            .map(String::as_str)
            .collect()
    }

    /// True when `id` is `ancestor` or builds on it.
    pub fn descends_from(&self, id: &str, ancestor: &str) -> bool {
        self.ancestors_inclusive([id]).contains(ancestor)
    }

    fn ancestors_inclusive<'a>(
        &self,
        start: impl IntoIterator<Item = &'a str>,
    ) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<&str> = start.into_iter().collect();
        while let Some(id) = stack.pop() {
            if let Some(revision) = self.by_id.get(id) {
                if seen.insert(id.to_owned()) {
                    stack.extend(revision.down.iter().map(String::as_str));
                }
            }
        }
        seen
    }

    fn heads_of(&self, applied: &BTreeSet<String>) -> BTreeSet<String> {
        applied
            .iter()
            .filter(|id| {
                !self
                    .children
                    .get(*id)
                    .is_some_and(|kids| kids.iter().any(|k| applied.contains(k)))
            })
            .cloned()
            .collect()
    }

    /// Everything the database has applied, refusing heads this history does not know.
    fn applied_from(&self, current: &BTreeSet<String>) -> Result<BTreeSet<String>> {
        for id in current {
            if !self.by_id.contains_key(id) {
                return Err(MigrationError::new(format!(
                    "database is at revision {id}, which is not in this migration history; \
                     refusing to continue"
                )));
            }
        }
        let applied = self.ancestors_inclusive(current.iter().map(String::as_str));
        if self.heads_of(&applied) != *current {
            return Err(MigrationError::new(
                "version table lists a revision that is an ancestor of another listed revision",
            ));
        }
        Ok(applied)
    }

    fn require(&self, id: &str) -> Result<()> {
        if self.by_id.contains_key(id) {
            Ok(())
        } else {
            Err(MigrationError::new(format!("unknown revision {id}")))
        }
    }

    fn build_plan(
        &self,
        direction: Direction,
        mut state: BTreeSet<String>,
        todo: Vec<String>,
    ) -> Plan {
        let before = self.heads_of(&state);
        let mut steps = Vec::with_capacity(todo.len());
        for id in todo {
            let heads_before = self.heads_of(&state);
            let Some(revision) = self.by_id.get(&id) else {
                continue;
            };
            let sha256 = match direction {
                Direction::Up => {
                    state.insert(id.clone());
                    revision.up_sha256.clone()
                }
                Direction::Down => {
                    state.remove(&id);
                    revision.down_sha256.clone()
                }
            };
            let heads_after = self.heads_of(&state);
            steps.push(Step {
                revision: id,
                direction,
                sha256,
                remove: heads_before.difference(&heads_after).cloned().collect(),
                add: heads_after.difference(&heads_before).cloned().collect(),
            });
        }
        Plan {
            before,
            steps,
            after: self.heads_of(&state),
        }
    }

    pub fn plan_upgrade(&self, current: &BTreeSet<String>, target: &Target) -> Result<Plan> {
        let applied = self.applied_from(current)?;
        let upper: Vec<String> = match target {
            Target::Head => {
                let heads = self.heads();
                if heads.len() != 1 {
                    return Err(MigrationError::new(
                        "multiple head revisions; name a target revision or merge them",
                    ));
                }
                heads.into_iter().map(str::to_owned).collect()
            }
            Target::Heads => self.heads().into_iter().map(str::to_owned).collect(),
            Target::Base => return Err(MigrationError::new("cannot upgrade to base")),
            Target::Revision(id) => {
                self.require(id)?;
                vec![id.clone()]
            }
        };
        let wanted = self.ancestors_inclusive(upper.iter().map(String::as_str));
        let todo: BTreeSet<String> = wanted.difference(&applied).cloned().collect();
        let mut ordered = self.walk_down(todo, &upper)?;
        ordered.reverse();
        Ok(self.build_plan(Direction::Up, applied, ordered))
    }

    pub fn plan_downgrade(&self, current: &BTreeSet<String>, target: &Target) -> Result<Plan> {
        let applied = self.applied_from(current)?;
        let keep = match target {
            Target::Base => BTreeSet::new(),
            Target::Revision(id) => {
                self.require(id)?;
                if !applied.contains(id) {
                    return Err(MigrationError::new(format!(
                        "{id} is not an applied revision; nothing to downgrade to"
                    )));
                }
                self.ancestors_inclusive([id.as_str()])
            }
            Target::Head | Target::Heads => {
                return Err(MigrationError::new("downgrade needs a revision or base"))
            }
        };
        let todo: BTreeSet<String> = applied.difference(&keep).cloned().collect();
        let open: Vec<String> = current.iter().cloned().collect();
        let ordered = self.walk_down(todo, &open)?;
        Ok(self.build_plan(Direction::Down, applied, ordered))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LockEntry {
    /// Alembic source file this pair was converted from, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python_sha256: Option<String>,
    pub up_sha256: String,
    pub down_sha256: String,
}

/// Checksums of the converted history. `default_engine` is the routing decision
/// for `--engine auto`: `native` on the Rust candidate; `alembic` is the
/// rollback/reference bridge, selected explicitly with `--engine alembic`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub schema: u32,
    pub default_engine: String,
    pub revisions: BTreeMap<String, LockEntry>,
}

impl Lock {
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| MigrationError::new(format!("{}: {e}", path.display())))?;
        let lock: Self = serde_json::from_str(&text)
            .map_err(|e| MigrationError::new(format!("{}: {e}", path.display())))?;
        if lock.schema != 1 || !matches!(lock.default_engine.as_str(), "alembic" | "native") {
            return Err(MigrationError::new("unsupported lock schema or engine"));
        }
        Ok(lock)
    }

    /// Re-pin `set`, keeping the Python provenance and engine of `previous`.
    pub fn from_set(set: &RevisionSet, previous: Option<&Lock>) -> Self {
        let revisions = set
            .by_id
            .values()
            .map(|r| {
                let old = previous.and_then(|p| p.revisions.get(&r.id));
                (
                    r.id.clone(),
                    LockEntry {
                        python: old.and_then(|e| e.python.clone()),
                        python_sha256: old.and_then(|e| e.python_sha256.clone()),
                        up_sha256: r.up_sha256.clone(),
                        down_sha256: r.down_sha256.clone(),
                    },
                )
            })
            .collect();
        Self {
            schema: 1,
            default_engine: previous.map_or_else(|| "native".into(), |p| p.default_engine.clone()),
            revisions,
        }
    }

    /// Fail when a SQL file was edited, added or removed without re-pinning.
    pub fn verify(&self, set: &RevisionSet) -> Result<()> {
        for (id, entry) in &self.revisions {
            let Some(revision) = set.get(id) else {
                return Err(MigrationError::new(format!(
                    "lock names missing revision {id}"
                )));
            };
            if revision.up_sha256 != entry.up_sha256 || revision.down_sha256 != entry.down_sha256 {
                return Err(MigrationError::new(format!(
                    "revision {id} differs from its pinned checksum"
                )));
            }
        }
        for id in set.ids_in_order() {
            if !self.revisions.contains_key(id) {
                return Err(MigrationError::new(format!("revision {id} is not pinned")));
            }
        }
        Ok(())
    }

    /// Drift guard against the historical Python: every converted pair must still
    /// match the Alembic file it came from, and no Python revision may be unconverted.
    pub fn verify_python(&self, versions_dir: &Path) -> Result<()> {
        let mut known = BTreeSet::new();
        for (id, entry) in &self.revisions {
            let (Some(file), Some(expected)) = (&entry.python, &entry.python_sha256) else {
                continue;
            };
            let text = std::fs::read_to_string(versions_dir.join(file))
                .map_err(|e| MigrationError::new(format!("{file}: {e}")))?;
            if sha256_hex(&text) != *expected {
                return Err(MigrationError::new(format!(
                    "{file} changed since {id} was converted; update the SQL pair and re-pin"
                )));
            }
            known.insert(file.clone());
        }
        let entries = std::fs::read_dir(versions_dir)
            .map_err(|e| MigrationError::new(format!("{}: {e}", versions_dir.display())))?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".py") && name != "__init__.py" && !known.contains(&name) {
                return Err(MigrationError::new(format!(
                    "Alembic revision {name} has no converted SQL pair"
                )));
            }
        }
        Ok(())
    }
}

/// Load a SQL history and require it to match its pinned `revisions.lock.json`.
pub fn load_verified(dir: &Path) -> Result<(RevisionSet, Lock)> {
    let set = RevisionSet::load_dir(dir)?;
    let lock = Lock::read(&dir.join(LOCK_FILE))?;
    lock.verify(&set)?;
    Ok((set, lock))
}

/// Only the exact values `development` and `test` are a local scratch context. Anything
/// else (unset, `production`, a typo such as `prod` or `Production`) is treated as real.
/// The environment string is self-declared, so on its own it never relaxes a guard: see
/// `is_local_dev_target`.
pub fn is_dev_or_test(environment: Option<&str>) -> bool {
    matches!(environment, Some("development" | "test"))
}

/// Database name -> the one port the dev compose publishes it on (`infra/dev/compose.yaml`:
/// postgres 54329, postgres-test 54330). `openvietgis` is also the production default name,
/// so the port is what makes a target the dev compose cluster. Same table as
/// `tools/native-dev-runtime.mjs` and `tools/ovg-ops/src/testdb.rs` (`DATABASE_PORTS`); a
/// test in `tests/spec085_migration_runner.rs` reads those files and the compose file.
pub const DEV_DATABASE_PORTS: [(&str, u16); 3] = [
    ("openvietgis", 54329),
    ("openvietgis_dev", 54329),
    ("openvietgis_test", 54330),
];

/// Host, explicit port and database of a `postgresql://` / `postgres://` URL, parsed as
/// strictly as `tools/ovg-ops/src/testdb.rs::parse_url`: no query (`?`), fragment or
/// backslash anywhere, no raw second `@` in the userinfo, no `%`, whitespace or control
/// characters in the host or database. `None` for anything ambiguous.
fn strict_target(url: &str) -> Option<(String, Option<u16>, String)> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "postgresql" | "postgres") || rest.contains(['#', '\\', '?']) {
        return None;
    }
    let (authority, tail) = rest.split_at(rest.find('/')?);
    let hostport = match authority.rfind('@') {
        Some(at) => {
            if authority[..at].contains('@') {
                return None;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    let (host, port_text) = if let Some(inner) = hostport.strip_prefix('[') {
        let close = inner.rfind(']')?;
        let after = &inner[close + 1..];
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        };
        (&inner[..close], port)
    } else {
        match hostport.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostport, None),
        }
    };
    let port = match port_text {
        Some(text) if !text.is_empty() => Some(text.parse::<u16>().ok()?),
        _ => None,
    };
    let database = tail.strip_prefix('/')?;
    let odd = |text: &str| text.chars().any(|c| c.is_whitespace() || c.is_control());
    if host.is_empty()
        || database.is_empty()
        || host.contains('%')
        || database.contains(['/', '%'])
        || odd(host)
        || odd(database)
    {
        return None;
    }
    Some((host.to_owned(), port, database.to_owned()))
}

/// True only for the dev compose cluster: host exactly `localhost`, `127.0.0.1` or `::1`
/// (`[::1]` in the URL), an explicit port, and a (database, port) pair from
/// `DEV_DATABASE_PORTS`. Anything else, including a tunnel to a real server on another
/// port or a prod-looking host, is not a local dev target whatever the environment says.
pub fn is_local_dev_target(url: &str) -> bool {
    let Some((host, Some(port), database)) = strict_target(url) else {
        return false;
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1")
        && DEV_DATABASE_PORTS
            .iter()
            .any(|(name, dev_port)| *name == database && *dev_port == port)
}

/// Owner/migration connection URL, failing closed: only `development`/`test` may fall back
/// to OPENVIETGIS_DATABASE_URL / DATABASE_URL, and only when that URL is the local dev
/// compose database (`is_local_dev_target`); every other case needs the explicit migration
/// URL. The restricted runtime role never migrates.
pub fn database_url_from_env(get: impl Fn(&str) -> Option<String>) -> Result<String> {
    let non_empty = |name: &str| get(name).filter(|v| !v.is_empty());
    let local = is_dev_or_test(get("OPENVIETGIS_ENVIRONMENT").as_deref());
    let (raw, fallback) = match non_empty("OPENVIETGIS_MIGRATION_DATABASE_URL") {
        Some(url) => (url, false),
        None if !local => {
            return Err(MigrationError::new(
                "OPENVIETGIS_MIGRATION_DATABASE_URL is required unless OPENVIETGIS_ENVIRONMENT \
                 is exactly development or test",
            ))
        }
        None => (
            non_empty("OPENVIETGIS_DATABASE_URL")
                .or_else(|| non_empty("DATABASE_URL"))
                .ok_or_else(|| MigrationError::new("no migration database URL is configured"))?,
            true,
        ),
    };
    // SQLAlchemy URLs carry a driver suffix that libpq style parsers reject.
    let url = raw.replacen("postgresql+psycopg://", "postgresql://", 1);
    if fallback && !is_local_dev_target(&url) {
        return Err(MigrationError::new(
            "the fallback database URL is not the local dev compose database; \
             set OPENVIETGIS_MIGRATION_DATABASE_URL",
        ));
    }
    let options = PgConnectOptions::from_str(&url)
        .map_err(|_| MigrationError::new("migration database URL is invalid"))?;
    if options.get_username() == RUNTIME_ROLE {
        return Err(MigrationError::new(
            "migrations must use the owner role, not the restricted runtime role",
        ));
    }
    Ok(url)
}

/// Database name of a migration URL (for the destructive-downgrade confirmation).
pub fn database_name(url: &str) -> Result<String> {
    let options = PgConnectOptions::from_str(url)
        .map_err(|_| MigrationError::new("migration database URL is invalid"))?;
    options
        .get_database()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| MigrationError::new("migration database URL names no database"))
}

/// What a run may destroy. A downgrade needs the caller to name the database it means to
/// roll back (`--allow-destructive <database name>`) unless the target really is the local
/// dev compose database AND the environment says development/test.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// OPENVIETGIS_ENVIRONMENT as given (informational; it never relaxes the rule alone).
    pub environment: Option<String>,
    /// Database name taken from the migration URL (never the URL itself).
    pub database: Option<String>,
    pub allow_destructive: Option<String>,
    /// `is_dev_or_test(environment)` AND `is_local_dev_target(url)`, decided at `new`.
    pub local_dev: bool,
}

impl Policy {
    pub fn new(
        environment: Option<String>,
        url: &str,
        allow_destructive: Option<String>,
    ) -> Result<Self> {
        Ok(Self {
            local_dev: is_dev_or_test(environment.as_deref()) && is_local_dev_target(url),
            environment,
            database: Some(database_name(url)?),
            allow_destructive,
        })
    }

    /// Refuse unless the target is the local dev database in a dev/test environment, or the
    /// confirmation equals the URL's database name. The message never carries the URL.
    pub fn authorize_destructive(&self) -> Result<()> {
        if self.local_dev {
            return Ok(());
        }
        match (&self.database, &self.allow_destructive) {
            (Some(database), Some(allowed)) if !database.is_empty() && database == allowed => {
                Ok(())
            }
            _ => Err(MigrationError::new(
                "refused: a downgrade needs --allow-destructive <database name> (equal to the \
                 database name of the migration URL) unless the target is the local dev compose \
                 database (localhost, 127.0.0.1 or [::1] on its published port) and \
                 OPENVIETGIS_ENVIRONMENT is exactly development or test",
            )),
        }
    }
}

pub fn validate_table_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 63
        && !name.as_bytes()[0].is_ascii_digit()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(MigrationError::new(
            "version table must match [a-z_][a-z0-9_]{0,62}",
        ))
    }
}

/// Serialises runners that share one version table.
fn advisory_key(table: &str) -> i64 {
    let digest = Sha256::digest(format!("ovg-migrate:{table}").as_bytes());
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(bytes)
}

async fn read_version_rows(
    conn: &mut PgConnection,
    relation: &str,
) -> Result<Option<BTreeSet<String>>> {
    let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(relation)
        .fetch_one(&mut *conn)
        .await?;
    if !exists {
        return Ok(None);
    }
    let rows = sqlx::query(&format!("SELECT version_num FROM {relation}"))
        .fetch_all(&mut *conn)
        .await?;
    let mut heads = BTreeSet::new();
    for row in rows {
        heads.insert(row.try_get::<String, _>("version_num")?);
    }
    Ok(Some(heads))
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub direction: Direction,
    /// False for a dry run: nothing was written.
    pub applied: bool,
    pub plan: Plan,
}

struct VersionTable<'a> {
    name: &'a str,
    schema: Option<&'static str>,
}

/// Plan (always) and, with `apply`, execute a run in ONE transaction. Without
/// `apply` the transaction is read-only and rolled back.
pub async fn run(
    conn: &mut PgConnection,
    set: &RevisionSet,
    table: &str,
    direction: Direction,
    target: &Target,
    apply: bool,
    policy: &Policy,
) -> Result<Report> {
    run_with_version_table(
        conn,
        set,
        VersionTable {
            name: table,
            schema: None,
        },
        direction,
        target,
        apply,
        policy,
    )
    .await
}

async fn run_with_version_table(
    conn: &mut PgConnection,
    set: &RevisionSet,
    table: VersionTable<'_>,
    direction: Direction,
    target: &Target,
    apply: bool,
    policy: &Policy,
) -> Result<Report> {
    let name = table.name;
    validate_table_name(name)?;
    let relation = match table.schema {
        Some(schema) => format!("\"{schema}\".\"{name}\""),
        None => format!("\"{name}\""),
    };
    let mut tx = conn.begin().await?;
    if apply {
        // Keep serializing with earlier runners that locked by table name.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(advisory_key(name))
            .execute(&mut *tx)
            .await?;
        if direction == Direction::Up {
            sqlx::query(&format!(
                "CREATE TABLE IF NOT EXISTS {relation} (version_num VARCHAR({MAX_REVISION_ID_LEN}) \
                 NOT NULL, CONSTRAINT \"{name}_pkc\" PRIMARY KEY (version_num))"
            ))
            .execute(&mut *tx)
            .await?;
        }
    } else {
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *tx)
            .await?;
    }
    let current = read_version_rows(&mut tx, &relation)
        .await?
        .unwrap_or_default();
    let plan = match direction {
        Direction::Up => set.plan_upgrade(&current, target)?,
        Direction::Down => set.plan_downgrade(&current, target)?,
    };
    if !apply {
        tx.rollback().await?;
        return Ok(Report {
            direction,
            applied: false,
            plan,
        });
    }
    // Anything that goes down, and any run to base, is destructive: checked after the
    // plan and before the first script, inside the locked transaction.
    if direction == Direction::Down && (*target == Target::Base || !plan.steps.is_empty()) {
        policy.authorize_destructive()?;
    }
    // Fix the transaction identity; every script must leave it unchanged.
    let xid = current_xid(&mut tx).await?;
    for step in &plan.steps {
        let revision = set
            .get(&step.revision)
            .ok_or_else(|| MigrationError::new("planned revision vanished"))?;
        let sql = match direction {
            Direction::Up => &revision.up_sql,
            Direction::Down => &revision.down_sql,
        };
        sqlx::raw_sql(sql).execute(&mut *tx).await.map_err(|e| {
            MigrationError::new(format!(
                "revision {} {:?} failed, whole run rolled back: {e}",
                step.revision, direction
            ))
        })?;
        if current_xid(&mut tx).await? != xid {
            return Err(MigrationError::new(format!(
                "revision {} changed the transaction (commit, rollback or restart); aborting",
                step.revision
            )));
        }
        write_version_rows(&mut tx, &relation, step).await?;
    }
    // The scripts must not have touched the version table behind the runner's back.
    if read_version_rows(&mut tx, &relation)
        .await?
        .unwrap_or_default()
        != plan.after
    {
        return Err(MigrationError::new(
            "version table does not match the plan after execution; rolled back",
        ));
    }
    tx.commit().await?;
    Ok(Report {
        direction,
        applied: true,
        plan,
    })
}

/// Transaction id of the runner's transaction (assigns one if needed). A script that
/// ended or restarted the transaction behind the runner's back yields another id.
async fn current_xid(conn: &mut PgConnection) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT txid_current()")
        .fetch_one(&mut *conn)
        .await?)
}

async fn write_version_rows(conn: &mut PgConnection, relation: &str, step: &Step) -> Result<()> {
    if let ([old], [new]) = (step.remove.as_slice(), step.add.as_slice()) {
        let done = sqlx::query(&format!(
            "UPDATE {relation} SET version_num = $1 WHERE version_num = $2"
        ))
        .bind(new)
        .bind(old)
        .execute(&mut *conn)
        .await?;
        if done.rows_affected() != 1 {
            return Err(MigrationError::new(
                "version table row changed concurrently",
            ));
        }
        return Ok(());
    }
    for old in &step.remove {
        let done = sqlx::query(&format!("DELETE FROM {relation} WHERE version_num = $1"))
            .bind(old)
            .execute(&mut *conn)
            .await?;
        if done.rows_affected() != 1 {
            return Err(MigrationError::new(
                "version table row changed concurrently",
            ));
        }
    }
    for new in &step.add {
        sqlx::query(&format!("INSERT INTO {relation} (version_num) VALUES ($1)"))
            .bind(new)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Read-only view for `status`: where the database is and what is pending.
pub async fn status(conn: &mut PgConnection, set: &RevisionSet, table: &str) -> Result<Report> {
    run(
        conn,
        set,
        table,
        Direction::Up,
        &Target::Head,
        false,
        &Policy::default(),
    )
    .await
}

/// Argument vector for the Alembic compatibility bridge (no shell involved).
pub fn alembic_args(ini: &str, direction: Direction, target: &str) -> Vec<String> {
    let verb = match direction {
        Direction::Up => "upgrade",
        Direction::Down => "downgrade",
    };
    vec!["-c".into(), ini.into(), verb.into(), target.into()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev(stem: &str, id: &str, parents: &str) -> Revision {
        let up = format!("-- revision: {id}\n-- down_revision: {parents}\nSELECT 1;\n");
        let down = format!("-- revision: {id}\nSELECT 2;\n");
        Revision::parse(stem, &up, &down).unwrap()
    }

    fn set(items: &[(&str, &str)]) -> RevisionSet {
        RevisionSet::new(items.iter().map(|(id, p)| rev(id, id, p)).collect()).unwrap()
    }

    fn heads(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }

    fn diamond() -> RevisionSet {
        // a -> b -> d(merge) ; a -> c -> d ; d -> e
        set(&[
            ("a", "none"),
            ("b", "a"),
            ("c", "a"),
            ("d", "b, c"),
            ("e", "d"),
        ])
    }

    fn ids(plan: &Plan) -> Vec<&str> {
        plan.steps.iter().map(|s| s.revision.as_str()).collect()
    }

    #[test]
    fn parses_headers_and_merge_parents() {
        let r = rev("d", "d", "b, c");
        assert_eq!(r.down, vec!["b", "c"]);
        assert!(rev("a", "a", "none").down.is_empty());
    }

    #[test]
    fn rejects_bad_headers_ids_and_transaction_control() {
        let down = "-- revision: x\n";
        assert!(Revision::parse("x", "-- revision: x\nSELECT 1;", down).is_err());
        assert!(Revision::parse("x", "-- down_revision: none\n", down).is_err());
        assert!(Revision::parse(
            "x",
            "-- revision: x\n-- down_revision: none\n",
            "-- revision: y\n"
        )
        .is_err());
        let long = "a".repeat(33);
        let up = format!("-- revision: {long}\n-- down_revision: none\n");
        let dn = format!("-- revision: {long}\n");
        assert!(Revision::parse("x", &up, &dn).is_err());
        let commit = "-- revision: x\n-- down_revision: none\nCOMMIT;\n";
        assert!(Revision::parse("x", commit, down).is_err());
        let meta = "-- revision: x\n-- down_revision: none\n\\i other.sql\n";
        assert!(Revision::parse("x", meta, down).is_err());
        let draft = "-- revision: x\n-- down_revision: none\n-- TODO(flagged): op.create_table(\n";
        assert!(Revision::parse("x", draft, down).is_err());
        // PL/pgSQL BEGIN / END blocks are not transaction control.
        let block = "-- revision: x\n-- down_revision: none\nDO $$\nBEGIN\n  NULL;\nEND $$;\n";
        assert!(Revision::parse("x", block, down).is_ok());
    }

    #[test]
    fn checksum_ignores_line_ending_conversion() {
        assert_eq!(sha256_hex("a\r\nb\r\n"), sha256_hex("a\nb\n"));
    }

    #[test]
    fn a_windows_checkout_parses_and_pins_identically() {
        let up = "-- revision: x\n-- down_revision: none\nSELECT 1;\n";
        let down = "-- revision: x\nSELECT 2;\n";
        let lf = Revision::parse("x", up, down).unwrap();
        let crlf = Revision::parse("x", &up.replace('\n', "\r\n"), &down.replace('\n', "\r\n"))
            .unwrap();
        assert_eq!((&lf.up_sha256, &lf.down_sha256), (&crlf.up_sha256, &crlf.down_sha256));
        assert_eq!(lf.up_sql, crlf.up_sql);
    }

    #[test]
    fn graph_validation() {
        assert!(RevisionSet::new(vec![]).is_err());
        assert!(RevisionSet::new(vec![rev("a", "a", "missing")]).is_err());
        assert!(RevisionSet::new(vec![rev("a", "a", "none"), rev("a2", "a", "none")]).is_err());
        assert!(RevisionSet::new(vec![rev("a", "a", "b"), rev("b", "b", "a")]).is_err());
        assert!(RevisionSet::new(vec![rev("a", "a", "a")]).is_err());
        assert!(RevisionSet::new(vec![rev("a", "a", "none"), rev("b", "b", "a, a")]).is_err());
    }

    #[test]
    fn order_follows_alembics_branch_walk_not_an_interleaving() {
        let s = diamond();
        // Alembic walks from the head: e, d, then branch b to its root, then c.
        // Reversed for an upgrade: the later branch (c) is applied before b.
        assert_eq!(s.ids_in_order(), ["a", "c", "b", "d", "e"]);
        assert_eq!(s.heads(), vec!["e"]);
    }

    #[test]
    fn a_branch_is_finished_before_the_next_one_starts() {
        // root -> x1 -> x2 ; root -> y1 -> y2 ; x2,y2 -> m. Interleaving x1,y1,x2,y2
        // would also be topological; Alembic applies each branch contiguously.
        let s = set(&[
            ("root", "none"),
            ("x1", "root"),
            ("x2", "x1"),
            ("y1", "root"),
            ("y2", "y1"),
            ("m", "x2, y2"),
        ]);
        assert_eq!(s.ids_in_order(), ["root", "y1", "y2", "x1", "x2", "m"]);
    }

    #[test]
    fn the_walk_is_deterministic_whatever_order_revisions_are_supplied() {
        let items = [
            ("a", "none"),
            ("b", "a"),
            ("c", "a"),
            ("d", "b, c"),
            ("e", "d"),
        ];
        let mut reversed = items;
        reversed.reverse();
        assert_eq!(set(&items).ids_in_order(), set(&reversed).ids_in_order());
    }

    #[test]
    fn fresh_database_upgrades_everything_with_merge_bookkeeping() {
        let plan = diamond().plan_upgrade(&heads(&[]), &Target::Head).unwrap();
        assert_eq!(ids(&plan), ["a", "c", "b", "d", "e"]);
        // a: insert; c: a->c; b: branch point already advanced -> insert b;
        // d: merge removes both open heads; e: d->e.
        assert_eq!(plan.steps[0].add, ["a"]);
        assert!(plan.steps[0].remove.is_empty());
        assert_eq!(
            (plan.steps[1].remove.clone(), plan.steps[1].add.clone()),
            (vec!["a".into()], vec!["c".into()])
        );
        assert_eq!(plan.steps[2].add, ["b"]);
        assert!(plan.steps[2].remove.is_empty());
        assert_eq!(plan.steps[3].remove, ["b", "c"]);
        assert_eq!(plan.steps[3].add, ["d"]);
        assert_eq!(plan.after, heads(&["e"]));
    }

    #[test]
    fn existing_database_continues_from_its_revision() {
        let s = diamond();
        let plan = s.plan_upgrade(&heads(&["d"]), &Target::Head).unwrap();
        assert_eq!(ids(&plan), ["e"]);
        assert!(s
            .plan_upgrade(&heads(&["e"]), &Target::Head)
            .unwrap()
            .steps
            .is_empty());
        // Both branch tips open (the pre-merge state).
        let open = s.plan_upgrade(&heads(&["b", "c"]), &Target::Head).unwrap();
        assert_eq!(ids(&open), ["d", "e"]);
    }

    #[test]
    fn refuses_unknown_or_inconsistent_database_state() {
        let s = diamond();
        assert!(s.plan_upgrade(&heads(&["zzz"]), &Target::Head).is_err());
        assert!(s.plan_upgrade(&heads(&["a", "b"]), &Target::Head).is_err());
        assert!(s
            .plan_upgrade(&heads(&[]), &Target::Revision("zzz".into()))
            .is_err());
        assert!(s.plan_upgrade(&heads(&[]), &Target::Base).is_err());
    }

    #[test]
    fn several_script_heads_need_an_explicit_target() {
        let s = set(&[("a", "none"), ("b", "a"), ("c", "a")]);
        assert!(s.plan_upgrade(&heads(&[]), &Target::Head).is_err());
        assert_eq!(
            ids(&s.plan_upgrade(&heads(&[]), &Target::Heads).unwrap()),
            ["a", "c", "b"]
        );
        assert_eq!(
            ids(&s
                .plan_upgrade(&heads(&[]), &Target::Revision("b".into()))
                .unwrap()),
            ["a", "b"]
        );
    }

    #[test]
    fn downgrade_reverses_in_reverse_order_and_restores_open_heads() {
        let s = diamond();
        let plan = s
            .plan_downgrade(&heads(&["e"]), &Target::Revision("d".into()))
            .unwrap();
        assert_eq!(ids(&plan), ["e"]);
        assert_eq!(
            (plan.steps[0].remove.clone(), plan.steps[0].add.clone()),
            (vec!["e".into()], vec!["d".into()])
        );
        // Undoing the merge re-opens both branch tips.
        let un_merge = s
            .plan_downgrade(&heads(&["d"]), &Target::Revision("b".into()))
            .unwrap();
        assert_eq!(ids(&un_merge), ["d", "c"]);
        assert_eq!(un_merge.steps[0].add, ["b", "c"]);
        assert_eq!(un_merge.after, heads(&["b"]));
        let base = s.plan_downgrade(&heads(&["e"]), &Target::Base).unwrap();
        assert_eq!(ids(&base), ["e", "d", "b", "c", "a"]);
        assert!(base.after.is_empty());
    }

    #[test]
    fn downgrade_rejects_non_applied_or_forward_targets() {
        let s = diamond();
        assert!(s
            .plan_downgrade(&heads(&["b"]), &Target::Revision("e".into()))
            .is_err());
        assert!(s.plan_downgrade(&heads(&["e"]), &Target::Head).is_err());
        assert!(s
            .plan_downgrade(&heads(&["e"]), &Target::Revision("zzz".into()))
            .is_err());
    }

    #[test]
    fn lock_detects_drift_and_unpinned_revisions() {
        let s = diamond();
        let lock = Lock::from_set(&s, None);
        assert_eq!(lock.default_engine, "native");
        assert!(lock.verify(&s).is_ok());
        let mut edited = lock.clone();
        if let Some(entry) = edited.revisions.get_mut("b") {
            entry.up_sha256 = "0".repeat(64);
        }
        assert!(edited.verify(&s).is_err());
        let mut missing = lock.clone();
        missing.revisions.remove("e");
        assert!(missing.verify(&s).is_err());
        let mut extra = lock;
        extra.revisions.insert(
            "z".into(),
            LockEntry {
                python: None,
                python_sha256: None,
                up_sha256: String::new(),
                down_sha256: String::new(),
            },
        );
        assert!(extra.verify(&s).is_err());
    }

    #[test]
    fn database_url_rules() {
        fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| (*v).to_owned())
            }
        }
        let owner = "postgresql+psycopg://owner:pw@db:5432/ovg";
        let url =
            database_url_from_env(env(&[("OPENVIETGIS_MIGRATION_DATABASE_URL", owner)])).unwrap();
        assert_eq!(url, "postgresql://owner:pw@db:5432/ovg");
        // Fallback URLs are for the exact values development/test only; anything else,
        // including unset and near-misses of "production", needs the migration URL.
        for environment in [
            "production",
            "prod",
            "Production",
            "PRODUCTION",
            "staging",
            " test",
            "",
        ] {
            assert!(
                database_url_from_env(env_with(environment, "OPENVIETGIS_DATABASE_URL", owner))
                    .is_err(),
                "{environment:?} must not fall back"
            );
            assert!(
                database_url_from_env(env_with(environment, "DATABASE_URL", owner)).is_err(),
                "{environment:?} must not fall back"
            );
            assert!(database_url_from_env(env_with(
                environment,
                "OPENVIETGIS_MIGRATION_DATABASE_URL",
                owner
            ))
            .is_ok());
        }
        // Even then the fallback must be the local dev compose database: a prod-looking
        // URL is refused, and so is a local one on the wrong port or database.
        let local = "postgresql+psycopg://owner:pw@localhost:54330/openvietgis_test";
        for environment in ["development", "test"] {
            for name in ["OPENVIETGIS_DATABASE_URL", "DATABASE_URL"] {
                assert!(database_url_from_env(env_with(environment, name, local)).is_ok());
                for bad in [
                    owner,
                    "postgresql://owner:pw@localhost:5432/openvietgis_test",
                    "postgresql://owner:pw@localhost:54330/openvietgis",
                    "postgresql://owner:pw@db.example.com:54330/openvietgis_test",
                ] {
                    assert!(
                        database_url_from_env(env_with(environment, name, bad)).is_err(),
                        "{bad} must not be a fallback"
                    );
                }
            }
        }
        // Unset environment is not a local context.
        assert!(database_url_from_env(env(&[("OPENVIETGIS_DATABASE_URL", owner)])).is_err());
        assert!(database_url_from_env(env(&[])).is_err());
        let runtime = "postgresql://openvietgis_runtime:pw@db/ovg";
        assert!(
            database_url_from_env(env(&[("OPENVIETGIS_MIGRATION_DATABASE_URL", runtime)])).is_err()
        );
    }

    fn env_with(environment: &str, name: &str, value: &str) -> impl Fn(&str) -> Option<String> {
        let pairs = vec![
            ("OPENVIETGIS_ENVIRONMENT".to_owned(), environment.to_owned()),
            (name.to_owned(), value.to_owned()),
        ];
        move |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn destructive_downgrades_outside_dev_test_need_the_database_name() {
        let url = "postgresql://owner:secret@db:5432/ovg_live";
        let policy = |environment: Option<&str>, allow: Option<&str>| {
            Policy::new(
                environment.map(str::to_owned),
                url,
                allow.map(str::to_owned),
            )
            .unwrap()
        };
        // `url` is not the dev compose database, so even the exact development/test values
        // do not relax the rule: the environment string is self-declared.
        for environment in [Some("development"), Some("test")] {
            assert!(policy(environment, None).authorize_destructive().is_err());
            assert!(policy(environment, Some("ovg_live"))
                .authorize_destructive()
                .is_ok());
        }
        // Everything else is refused without it, including unset and near-misses.
        for environment in [
            Some("production"),
            Some("prod"),
            Some("Test"),
            Some(""),
            None,
        ] {
            assert!(policy(environment, None).authorize_destructive().is_err());
            assert!(policy(environment, Some("other_db"))
                .authorize_destructive()
                .is_err());
            assert!(policy(environment, Some(""))
                .authorize_destructive()
                .is_err());
            assert!(policy(environment, Some("ovg_live"))
                .authorize_destructive()
                .is_ok());
        }
        // The refusal never carries the URL, its password or the database name.
        let message = policy(Some("production"), None)
            .authorize_destructive()
            .unwrap_err()
            .to_string();
        assert!(!message.contains("secret") && !message.contains("postgresql://"));
        assert!(!message.contains("ovg_live"));
        // The default policy (used by dry runs and status) refuses a destructive run.
        assert!(Policy::default().authorize_destructive().is_err());
    }

    #[test]
    fn dev_test_relaxation_needs_the_local_dev_compose_target() {
        let policy = |environment: Option<&str>, url: &str, allow: Option<&str>| {
            Policy::new(environment.map(str::to_owned), url, allow.map(str::to_owned)).unwrap()
        };
        // The compose table, on the loopback names, with the exact dev/test environment.
        for url in [
            "postgresql://o:pw@127.0.0.1:54330/openvietgis_test",
            "postgresql://o:pw@localhost:54330/openvietgis_test",
            "postgresql://o:pw@localhost:54329/openvietgis",
            "postgres://o:pw@localhost:54329/openvietgis_dev",
            "postgresql://o:pw@[::1]:54329/openvietgis",
        ] {
            for environment in ["development", "test"] {
                assert!(
                    policy(Some(environment), url, None)
                        .authorize_destructive()
                        .is_ok(),
                    "{url} / {environment}"
                );
            }
            // The environment string alone is never enough, whatever the target.
            for environment in [None, Some("production"), Some("Test")] {
                assert!(policy(environment, url, None)
                    .authorize_destructive()
                    .is_err());
            }
        }
        // A prod-looking host or a non-loopback address is refused even with environment=test,
        // with the compose port and database name; only the explicit flag lets it through.
        for url in [
            "postgresql://o:pw@db.example.com:54330/openvietgis_test",
            "postgresql://o:pw@10.0.0.5:54329/openvietgis",
            "postgresql://o:pw@localhost.example.com:54329/openvietgis",
            "postgresql://o:pw@0.0.0.0:54329/openvietgis",
        ] {
            let refused = policy(Some("test"), url, None);
            assert!(refused.authorize_destructive().is_err(), "{url}");
        }
        let name = "openvietgis_test";
        assert!(
            policy(
                Some("test"),
                "postgresql://o:pw@db.example.com:54330/openvietgis_test",
                Some(name)
            )
            .authorize_destructive()
            .is_ok()
        );
        // Wrong port, default port, no port, or a database on the other compose port.
        for url in [
            "postgresql://o:pw@localhost:5432/openvietgis_test",
            "postgresql://o:pw@localhost:54329/openvietgis_test",
            "postgresql://o:pw@localhost:54330/openvietgis",
            "postgresql://o:pw@localhost/openvietgis_test",
            "postgresql://o:pw@localhost:54330/ovg_live",
        ] {
            assert!(
                policy(Some("test"), url, None).authorize_destructive().is_err(),
                "{url}"
            );
        }
        // Ambiguous URLs are never local: query, fragment, backslash, escapes, second `@`.
        for url in [
            "postgresql://o:pw@localhost:54330/openvietgis_test?host=db.example.com",
            "postgresql://o:pw@localhost:54330/openvietgis_test?",
            "postgresql://o:pw@localhost:54330/openvietgis_test#x",
            "postgresql://o:pw@localhost:54330\\@db.example.com/openvietgis_test",
            "postgresql://o:pw@lo%63alhost:54330/openvietgis_test",
            "postgresql://o:pw@localhost:54330/openvietgis%5Ftest",
            "mysql://o:pw@localhost:54330/openvietgis_test",
            "postgresql://o:pw@localhost@db.example.com:54329/openvietgis",
        ] {
            assert!(!is_local_dev_target(url), "{url}");
        }
        // The refusal still never carries the URL.
        let message = policy(
            Some("test"),
            "postgresql://o:secret@db.example.com:54330/openvietgis_test",
            None,
        )
        .authorize_destructive()
        .unwrap_err()
        .to_string();
        assert!(!message.contains("secret") && !message.contains("db.example.com"));
    }

    #[test]
    fn database_name_comes_from_the_url_and_must_exist() {
        assert_eq!(database_name("postgresql://u:p@h:5432/ovg").unwrap(), "ovg");
        assert!(database_name("postgresql://u:p@h:5432").is_err());
        assert!(database_name("not a url").is_err());
    }

    #[test]
    fn transaction_control_cannot_hide_behind_other_tokens_or_comments() {
        let id = "x";
        for sql in [
            "SELECT 1; COMMIT;",
            "SELECT 1;COMMIT",
            "SELECT 1 /* a */ ; /* b */ commit ;",
            "SELECT 1;\n-- note\nEND;",
            "end",
            "SELECT 1; ROLLBACK;",
            "SELECT 1; ABORT;",
            "SELECT 1; COMMIT AND CHAIN;",
            "SELECT 1; BEGIN;",
            "SELECT 1; START TRANSACTION;",
            "SELECT 1; BEGIN ISOLATION LEVEL SERIALIZABLE;",
            "SAVEPOINT a;",
            "SELECT 1; RELEASE SAVEPOINT a;",
            "SELECT 1; ROLLBACK TO SAVEPOINT a;",
            "PREPARE TRANSACTION 'a';",
            "SET TRANSACTION READ WRITE;",
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE;",
            // A plain string ends at its second quote: the backslash is literal.
            r"SELECT 'a\'; COMMIT;",
            // A closed dollar body and comment do not hide what follows them.
            "DO $$ BEGIN NULL; END $$; COMMIT;",
            "/* open */ COMMIT;",
            "SELECT $a$ $$ $a$; COMMIT;",
            // psql meta commands, anywhere outside quotes and comments.
            r"SELECT 1;\i other.sql",
            r"SELECT 1 \gset",
            // Unterminated constructs fail closed.
            "SELECT 'open",
            "SELECT $$ open",
            "SELECT 1; /* open",
            "SELECT \"open",
        ] {
            assert!(check_script(id, sql).is_err(), "must be refused: {sql:?}");
        }
    }

    #[test]
    fn quoted_comment_and_dollar_text_is_not_transaction_control() {
        let id = "x";
        for sql in [
            "SELECT '; COMMIT;';",
            "SELECT 'it''s; COMMIT;';",
            r"SELECT E'it\'s; COMMIT;';",
            r"SELECT E'\\'; SELECT 2;",
            "SELECT $$; COMMIT; $$;",
            "SELECT $tag$ $$; ROLLBACK; $tag$;",
            "SELECT \"commit\";",
            "-- ; COMMIT\nSELECT 1;",
            "/* ; COMMIT /* nested ; END */ ; ABORT */ SELECT 1;",
            "DO $$\nBEGIN\n  IF true THEN NULL; END IF;\nEND\n$$;",
            "CREATE FUNCTION f() RETURNS void LANGUAGE plpgsql AS $body$ BEGIN COMMIT; END $body$;",
            "SET CONSTRAINTS ALL IMMEDIATE;",
            "SET LOCAL search_path = pg_catalog;",
            "ALTER TABLE t ADD CONSTRAINT c CHECK (x ~ '^[a-f0-9]{64}$');",
            "SELECT 'ARRAY[a]' ~ 'ARRAY\\[a\\]';",
            "SELECT 1 AS \"end\";",
        ] {
            assert!(check_script(id, sql).is_ok(), "must be accepted: {sql:?}");
        }
    }

    #[test]
    fn table_names_are_restricted_identifiers() {
        assert!(validate_table_name("alembic_version").is_ok());
        assert!(validate_table_name("alembic_version_house_numbering").is_ok());
        assert!(validate_table_name("x\"; DROP TABLE y; --").is_err());
        assert!(validate_table_name("1abc").is_err());
        assert!(validate_table_name("").is_err());
    }

    #[test]
    fn bridge_arguments_are_a_plain_vector() {
        assert_eq!(
            alembic_args("apps/api/alembic.ini", Direction::Up, "head"),
            ["-c", "apps/api/alembic.ini", "upgrade", "head"]
        );
    }
}
