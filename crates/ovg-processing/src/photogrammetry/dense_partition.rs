//! Dense reconstruction clustering with a shared registered camera model.
//! Ordered input should follow spatial or flight order; neighbors must be
//! externally qualified by verified tracks/geometry, not filename proximity.
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    InsufficientOverlap,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cluster {
    pub id: u32,
    pub core: Vec<String>,
    pub references: BTreeMap<String, Vec<String>>,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub core_size: usize,
    pub max_images: usize,
    pub max_sources: u16,
    pub max_clusters: usize,
    pub max_total_references: usize,
}
fn safe(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && !s.starts_with("__")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
pub fn plan(
    names: &[String],
    neighbors: &BTreeMap<String, Vec<String>>,
    p: Policy,
) -> Result<Vec<Cluster>, Error> {
    if names.len() < 2
        || names.len() > 100000
        || p.core_size == 0
        || p.core_size > p.max_images
        || p.max_images > 4096
        || !(1..=64).contains(&p.max_sources)
        || p.max_clusters == 0
        || p.max_clusters > 100000
        || p.max_total_references == 0
        || p.max_total_references > 1_000_000
    {
        return Err(Error::Invalid);
    }
    let all: BTreeSet<_> = names.iter().map(String::as_str).collect();
    if all.len() != names.len() || names.iter().any(|s| !safe(s)) || neighbors.len() != names.len()
    {
        return Err(Error::Invalid);
    }
    for (name, ns) in neighbors {
        if !all.contains(name.as_str()) || ns.is_empty() || ns.len() > 256 {
            return Err(Error::Invalid);
        }
        let mut seen = BTreeSet::new();
        for n in ns {
            if n == name || !all.contains(n.as_str()) || !seen.insert(n) {
                return Err(Error::Invalid);
            }
        }
    }
    let mut out = Vec::new();
    let mut total = 0usize;
    for core in names.chunks(p.core_size) {
        if out.len() >= p.max_clusters {
            return Err(Error::Limit);
        }
        let mut refs: BTreeSet<String> = core.iter().cloned().collect();
        for name in core {
            refs.extend(
                neighbors[name]
                    .iter()
                    .take(usize::from(p.max_sources))
                    .cloned(),
            );
            if refs.len() > p.max_images {
                return Err(Error::Limit);
            }
        }
        let mut map = BTreeMap::new();
        for name in &refs {
            let sources: Vec<String> = neighbors[name]
                .iter()
                .filter(|n| refs.contains(*n))
                .take(usize::from(p.max_sources))
                .cloned()
                .collect();
            if sources.is_empty() {
                return Err(Error::InsufficientOverlap);
            }
            map.insert(name.clone(), sources);
        }
        total = total.checked_add(map.len()).ok_or(Error::Limit)?;
        if total > p.max_total_references {
            return Err(Error::Limit);
        }
        out.push(Cluster {
            id: out.len() as u32,
            core: core.to_vec(),
            references: map,
        });
    }
    Ok(out)
}
/// Explicit source lists and core-only fusion list. Each referenced neighbor
/// also has a depth-map job for geometric consistency within this cluster.
pub fn config(c: &Cluster, names: &[String], max_sources: u16) -> Result<(String, String), Error> {
    if c.core.is_empty()
        || c.references.is_empty()
        || c.references.len() > 4096
        || !(1..=64).contains(&max_sources)
        || names.len() > 100000
    {
        return Err(Error::Invalid);
    }
    let all: BTreeSet<_> = names.iter().map(String::as_str).collect();
    if all.len() != names.len() || names.iter().any(|s| !safe(s)) {
        return Err(Error::Invalid);
    }
    let mut core = BTreeSet::new();
    for n in &c.core {
        if !c.references.contains_key(n) || !core.insert(n) {
            return Err(Error::Invalid);
        }
    }
    let mut patch = String::new();
    for (name, ns) in &c.references {
        if !all.contains(name.as_str()) || ns.is_empty() || ns.len() > usize::from(max_sources) {
            return Err(Error::Invalid);
        }
        let mut seen = BTreeSet::new();
        for n in ns {
            if n == name || !c.references.contains_key(n) || !seen.insert(n) {
                return Err(Error::Invalid);
            }
        }
        patch.push_str(name);
        patch.push('\n');
        patch.push_str(&ns.join(", "));
        patch.push('\n');
        if patch.len() > 32 * 1024 * 1024 {
            return Err(Error::Limit);
        }
    }
    Ok((patch, format!("{}\n", c.core.join("\n"))))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> (Vec<String>, BTreeMap<String, Vec<String>>) {
        let names: Vec<String> = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let n = [
            ("a.jpg", vec!["b.jpg"]),
            ("b.jpg", vec!["a.jpg", "c.jpg"]),
            ("c.jpg", vec!["d.jpg", "b.jpg"]),
            ("d.jpg", vec!["c.jpg"]),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.into_iter().map(str::to_owned).collect()))
        .collect();
        (names, n)
    }
    #[test]
    fn core_once_with_overlap() {
        let (n, g) = input();
        let p = Policy {
            core_size: 2,
            max_images: 3,
            max_sources: 2,
            max_clusters: 2,
            max_total_references: 6,
        };
        let c = plan(&n, &g, p).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].core, n[..2]);
        assert_eq!(c[0].references.len(), 3);
        let (patch, fusion) = config(&c[0], &n, 2).unwrap();
        assert!(patch.contains("b.jpg\na.jpg, c.jpg\n"));
        assert_eq!(fusion, "a.jpg\nb.jpg\n");
        assert!(plan(&n, &g, Policy { max_images: 2, ..p }).is_err());
    }
    #[test]
    fn rejects_external_neighbor() {
        let (n, g) = input();
        let p = Policy {
            core_size: 2,
            max_images: 3,
            max_sources: 2,
            max_clusters: 2,
            max_total_references: 6,
        };
        let mut c = plan(&n, &g, p).unwrap().remove(0);
        c.references.get_mut("a.jpg").unwrap().push("d.jpg".into());
        assert!(config(&c, &n, 2).is_err());
    }
}
