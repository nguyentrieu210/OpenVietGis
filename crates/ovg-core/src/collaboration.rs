//! Portable collaboration decisions. Storage/HTTP adapters supply verified
//! snapshots and hold the authoritative transaction while committing a result.

use serde_json::{Map, Value};
use std::collections::HashSet;

pub const ATTRIBUTE_REBASE_V1: &str = "independent-attributes-v1";
/// Independent features rebase whole operations; a feature touched in
/// between falls back to the attribute merge, otherwise it conflicts.
pub const FEATURE_REBASE_V1: &str = "independent-features-v1";

/// Follow a newest-first immutable history back to an exact opaque base.
/// Missing links, an unexpected head, or a history beyond the limit fail closed.
pub fn revision_chain<T: Copy>(
    current: &str,
    base: &str,
    history: &[(T, String, String)],
    max_steps: usize,
) -> Option<Vec<T>> {
    let mut chain = Vec::new();
    let mut cursor = current;
    let mut visited = HashSet::from([current]);
    for (id, previous, resulting) in history {
        if cursor == base || chain.len() >= max_steps || resulting != cursor {
            break;
        }
        // Repeating an opaque revision cannot establish a valid history.
        if !visited.insert(previous.as_str()) {
            return None;
        }
        chain.push(*id);
        cursor = previous;
    }
    (cursor == base).then_some(chain)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttributeMergeError {
    IncompleteSnapshot,
    ConflictingFields(Vec<String>),
}

/// Merge canonical, complete field maps pinned to the same schema. Missing
/// fields are distinct from explicit null: this profile refuses incomplete
/// snapshots rather than silently deleting values. No authority, schema or
/// database constraints are decided here.
pub fn merge_complete_attributes(
    base: &Map<String, Value>,
    local: &Map<String, Value>,
    current: &Map<String, Value>,
) -> Result<Map<String, Value>, AttributeMergeError> {
    if base.len() != local.len()
        || base.len() != current.len()
        || base
            .keys()
            .any(|key| !local.contains_key(key) || !current.contains_key(key))
    {
        return Err(AttributeMergeError::IncompleteSnapshot);
    }
    let mut merged = current.clone();
    let mut conflicts = Vec::new();
    for (key, original) in base {
        let ours = &local[key];
        let theirs = &current[key];
        if ours == original {
            continue;
        }
        if theirs == original || ours == theirs {
            merged.insert(key.clone(), ours.clone());
        } else {
            conflicts.push(key.clone());
        }
    }
    if conflicts.is_empty() {
        Ok(merged)
    } else {
        conflicts.sort();
        Err(AttributeMergeError::ConflictingFields(conflicts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn history_requires_exact_continuous_base_and_bound() {
        let links = vec![
            (3, "r2".into(), "r3".into()),
            (2, "r1".into(), "r2".into()),
            (1, "r0".into(), "r1".into()),
        ];
        assert_eq!(revision_chain("r3", "r0", &links, 3), Some(vec![3, 2, 1]));
        assert_eq!(revision_chain("r3", "r2", &links, 1), Some(vec![3]));
        assert_eq!(revision_chain("r3", "r3", &links, 0), Some(vec![]));
        assert_eq!(revision_chain("r3", "r0", &links, 2), None);
        assert_eq!(revision_chain("r3", "r0", &links[1..], 3), None);
        assert_eq!(revision_chain("r3", "unknown", &links, 3), None);
        assert_eq!(
            revision_chain("r3", "r0", &[(1, "r3".into(), "r3".into())], 3),
            None
        );
        let cycle = [
            (3, "r2".into(), "r3".into()),
            (2, "r3".into(), "r2".into()),
            (1, "r0".into(), "r3".into()),
        ];
        assert_eq!(revision_chain("r3", "r0", &cycle, 3), None);
    }

    #[test]
    fn independent_fields_and_convergent_values_merge() {
        let base = map(json!({"a":1,"b":"old","c":null}));
        let local = map(json!({"a":2,"b":"old","c":null}));
        let current = map(json!({"a":1,"b":"new","c":true}));
        assert_eq!(
            merge_complete_attributes(&base, &local, &current).unwrap(),
            map(json!({"a":2,"b":"new","c":true}))
        );
        assert_eq!(
            merge_complete_attributes(&base, &local, &local).unwrap(),
            local
        );
    }

    #[test]
    fn same_field_conflict_is_atomic_and_sorted() {
        let base = map(json!({"z":1,"a":0,"b":null}));
        let local = map(json!({"z":2,"a":1,"b":null}));
        let current = map(json!({"z":3,"a":2,"b":"keep"}));
        assert_eq!(
            merge_complete_attributes(&base, &local, &current),
            Err(AttributeMergeError::ConflictingFields(vec![
                "a".into(),
                "z".into()
            ]))
        );
    }

    #[test]
    fn explicit_null_is_a_change_but_missing_fields_are_not_a_patch() {
        let base = map(json!({"a":"old","b":0}));
        let local = map(json!({"a":null,"b":0}));
        let current = map(json!({"a":"old","b":1}));
        assert_eq!(
            merge_complete_attributes(&base, &local, &current).unwrap(),
            map(json!({"a":null,"b":1}))
        );
        assert_eq!(
            merge_complete_attributes(&base, &map(json!({"b":0})), &current),
            Err(AttributeMergeError::IncompleteSnapshot)
        );
        assert_eq!(
            merge_complete_attributes(&base, &local, &map(json!({"a":"old","c":1}))),
            Err(AttributeMergeError::IncompleteSnapshot)
        );
    }
}
