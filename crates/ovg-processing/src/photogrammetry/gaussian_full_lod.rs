//! Full-SH hierarchy over immutable compressed spatial shards.
//! Coarse levels are deterministic representative subsets, not trained LOD.
//! Leaf payloads remain byte-identical to the source compressed package.
use super::{
    disk_store, gaussian_codec as codec, gaussian_frustum as frustum, gaussian_shards as shards,
    ortho::Camera,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, BinaryHeap},
    fs,
    path::Path,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Shard(shards::Error),
    Store(disk_store::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub coarse_points: u32,
    pub max_nodes: usize,
    pub max_bytes: u64,
    pub max_work_bytes: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub children: Vec<usize>,
    pub original_points: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hierarchy {
    pub version: u32,
    pub package_sha256: String,
    pub root: usize,
    pub original_points: u64,
    pub nodes: Vec<Node>,
}
#[derive(Debug)]
pub struct Package {
    pub hierarchy_sha256: String,
    pub hierarchy: Hierarchy,
    pub manifest: shards::Manifest,
}
fn payload(store: &disk_store::Store, s: &shards::Shard) -> Result<Vec<u8>, Error> {
    let path = store
        .verified_path(&s.sha256, s.bytes)
        .map_err(Error::Store)?;
    let b = disk_store::bounded_read(&path, s.bytes).map_err(Error::Store)?;
    if b.len() as u64 != s.bytes || disk_store::hash(&b) != s.sha256 {
        return Err(Error::Invalid);
    }
    Ok(b)
}
/// Builds a binary spatial hierarchy in bottom-up order. Adjacent leaves are
/// sorted by bucket key; bounding boxes, rather than bucket IDs, drive culling.
pub fn build(
    source: &Path,
    source_sha: &str,
    output: &Path,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Package, Error> {
    if !source.is_absolute()
        || !output.is_absolute()
        || output.exists()
        || output.starts_with(source)
        || p.coarse_points == 0
        || p.coarse_points > 65536
        || p.max_nodes == 0
        || p.max_nodes > 100000
    {
        return Err(Error::Invalid);
    }
    let src = shards::open(source, source_sha).map_err(Error::Shard)?;
    let total_nodes = src
        .shards
        .len()
        .checked_mul(2)
        .and_then(|v| v.checked_sub(1))
        .ok_or(Error::Limit)?;
    let work = total_nodes as u64 * 2048 + 3 * 65536 * 140 * 2 + 64 * 1024 * 1024;
    if total_nodes > p.max_nodes || work > p.max_work_bytes {
        return Err(Error::Limit);
    }
    let stride = codec::stride(src.degree).map_err(|_| Error::Invalid)?;
    let input = disk_store::Store::open(source).map_err(Error::Store)?;
    fs::create_dir(output)?;
    let result = (|| {
        let store = disk_store::Store::open(output).map_err(Error::Store)?;
        let mut order: Vec<usize> = (0..src.shards.len()).collect();
        order.sort_by_key(|&i| (src.shards[i].bucket, i));
        let mut entries = Vec::<shards::Shard>::with_capacity(total_nodes);
        let mut nodes = Vec::<Node>::with_capacity(total_nodes);
        let mut bytes = 0u64;
        let mut count = 0u64;
        for i in order {
            if stop() {
                return Err(Error::Cancelled);
            }
            let s = &src.shards[i];
            bytes = bytes.checked_add(s.bytes).ok_or(Error::Limit)?;
            if bytes > p.max_bytes {
                return Err(Error::Limit);
            }
            let b = payload(&input, s)?;
            let (sha, n) = store.put(&b).map_err(Error::Store)?;
            if sha != s.sha256 || n != s.bytes {
                return Err(Error::Invalid);
            }
            entries.push(s.clone());
            nodes.push(Node {
                children: vec![],
                original_points: u64::from(s.count),
            });
            count += u64::from(s.count);
        }
        let mut frontier: Vec<usize> = (0..entries.len()).collect();
        while frontier.len() > 1 {
            let mut next = Vec::with_capacity(frontier.len().div_ceil(2));
            for pair in frontier.chunks(2) {
                if stop() {
                    return Err(Error::Cancelled);
                }
                if pair.len() == 1 {
                    next.push(pair[0]);
                    continue;
                }
                let (a, b) = (&entries[pair[0]], &entries[pair[1]]);
                let n = u64::from(a.count) + u64::from(b.count);
                let k = u64::from(p.coarse_points).min(n);
                let len = k * stride as u64;
                bytes = bytes.checked_add(len).ok_or(Error::Limit)?;
                count = count.checked_add(k).ok_or(Error::Limit)?;
                if bytes > p.max_bytes || count > 100_000_000 {
                    return Err(Error::Limit);
                }
                let x = payload(&store, a)?;
                let y = payload(&store, b)?;
                let mut data = Vec::with_capacity(len as usize);
                for j in 0..k {
                    let index = j * n / k;
                    let (src, offset) = if index < u64::from(a.count) {
                        (&x, index)
                    } else {
                        (&y, index - u64::from(a.count))
                    };
                    let at = offset as usize * stride;
                    data.extend(&src[at..at + stride]);
                }
                let (sha256, bytes) = store.put(&data).map_err(Error::Store)?;
                let parent = shards::Shard {
                    bucket: a.bucket,
                    min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
                    max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
                    count: k as u32,
                    sha256,
                    bytes,
                };
                let original_points = nodes[pair[0]]
                    .original_points
                    .checked_add(nodes[pair[1]].original_points)
                    .ok_or(Error::Limit)?;
                next.push(entries.len());
                entries.push(parent);
                nodes.push(Node {
                    children: pair.to_vec(),
                    original_points,
                });
            }
            frontier = next;
        }
        let m = shards::Manifest {
            version: 1,
            model_sha256: src.model_sha256.clone(),
            degree: src.degree,
            step: src.step,
            support_sigma: src.support_sigma,
            count,
            shards: entries,
        };
        let manifest = serde_json::to_vec(&m).map_err(|_| Error::Invalid)?;
        let h = Hierarchy {
            version: 1,
            package_sha256: disk_store::hash(&manifest),
            root: frontier[0],
            original_points: src.count,
            nodes,
        };
        validate(&m, &h)?;
        let meta = serde_json::to_vec(&h).map_err(|_| Error::Invalid)?;
        if manifest.len() > 32 * 1024 * 1024
            || meta.len() > 32 * 1024 * 1024
            || bytes
                .checked_add((manifest.len() + meta.len()) as u64)
                .is_none_or(|v| v > p.max_bytes)
        {
            return Err(Error::Limit);
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        if !disk_store::publish_new(output, "shards.json", &manifest).map_err(Error::Store)?
            || !disk_store::publish_new(output, "hierarchy.json", &meta).map_err(Error::Store)?
        {
            return Err(Error::Invalid);
        }
        Ok(Package {
            hierarchy_sha256: disk_store::hash(&meta),
            hierarchy: h,
            manifest: m,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(output);
    }
    result
}
pub fn open(root: &Path, expected: &str) -> Result<Package, Error> {
    if !root.is_absolute() || !super::digest(expected) {
        return Err(Error::Invalid);
    }
    let path = root.join("hierarchy.json");
    if !fs::symlink_metadata(&path)?.file_type().is_file() {
        return Err(Error::Invalid);
    }
    let b = disk_store::bounded_read(&path, 32 * 1024 * 1024).map_err(Error::Store)?;
    if disk_store::hash(&b) != expected {
        return Err(Error::Invalid);
    }
    let h: Hierarchy = serde_json::from_slice(&b).map_err(|_| Error::Invalid)?;
    let m = shards::open(root, &h.package_sha256).map_err(Error::Shard)?;
    validate(&m, &h)?;
    Ok(Package {
        hierarchy_sha256: expected.into(),
        hierarchy: h,
        manifest: m,
    })
}
pub(super) fn validate(m: &shards::Manifest, h: &Hierarchy) -> Result<(), Error> {
    shards::validate(m).map_err(Error::Shard)?;
    if h.version != 1
        || !super::digest(&h.package_sha256)
        || h.nodes.len() != m.shards.len()
        || h.nodes.is_empty()
        || h.root != h.nodes.len() - 1
        || h.original_points == 0
        || h.original_points != h.nodes[h.root].original_points
    {
        return Err(Error::Invalid);
    }
    let mut parents = vec![0u8; h.nodes.len()];
    for (i, n) in h.nodes.iter().enumerate() {
        let s = &m.shards[i];
        if n.original_points < u64::from(s.count) {
            return Err(Error::Invalid);
        }
        if n.children.is_empty() {
            if n.original_points != u64::from(s.count) {
                return Err(Error::Invalid);
            }
            continue;
        }
        if n.children.len() != 2 {
            return Err(Error::Invalid);
        }
        let mut count = 0u64;
        for &j in &n.children {
            if j >= i {
                return Err(Error::Invalid);
            }
            parents[j] = parents[j].checked_add(1).ok_or(Error::Invalid)?;
            let c = &m.shards[j];
            if !(0..3).all(|k| c.min[k] >= s.min[k] && c.max[k] <= s.max[k]) {
                return Err(Error::Invalid);
            }
            count = count
                .checked_add(h.nodes[j].original_points)
                .ok_or(Error::Limit)?;
        }
        if count != n.original_points {
            return Err(Error::Invalid);
        }
    }
    if parents[..h.root].iter().any(|v| *v != 1) {
        return Err(Error::Invalid);
    }
    Ok(())
}
#[derive(Clone, Copy)]
struct Item(f64, usize);
impl PartialEq for Item {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == std::cmp::Ordering::Equal
    }
}
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0).then_with(|| o.1.cmp(&self.1))
    }
}
/// Select disjoint visible frontier, refine only if all visible children fit.
/// Projected box size is a heuristic; coarse quality is not certified.
pub fn select(
    m: &shards::Manifest,
    h: &Hierarchy,
    c: Camera,
    w: u32,
    height: u32,
    p: shards::ViewPolicy,
    target_px: f64,
    mut stop: impl FnMut() -> bool,
) -> Result<shards::Selection, Error> {
    validate(m, h)?;
    if !target_px.is_finite()
        || target_px <= 0.
        || !c.valid()
        || w == 0
        || height == 0
        || w > 8192
        || height > 8192
        || u64::from(w) * u64::from(height) > 4194304
        || p.max_points == 0
        || p.max_points > 500000
        || p.max_shards == 0
        || p.max_shards > 4096
    {
        return Err(Error::Invalid);
    }
    let stride = (14 + codec::coefficients(m.degree).map_err(|_| Error::Invalid)?) as u64 * 4;
    let frame = u64::from(w) * u64::from(height) * 64;
    let cost = |n: u64| n * (stride * 4 + 128) + frame;
    let fits = |n: u64, k: usize| {
        n <= p.max_points
            && k <= p.max_shards
            && n * stride <= p.max_decoded_bytes
            && cost(n) <= p.estimated_gpu_bytes
    };
    let visible = |i: usize| {
        let s = &m.shards[i];
        frustum::visible(
            frustum::Bounds {
                min: s.min,
                max: s.max,
            },
            c,
            w,
            height,
            p.near,
            p.far,
            p.pad_px,
        )
        .map_err(|_| Error::Invalid)
    };
    let score = |i: usize| {
        let s = &m.shards[i];
        let (mut d, mut size) = (0f64, 0f64);
        for k in 0..3 {
            d = d.hypot((s.min[k] - c.center[k]).max(c.center[k] - s.max[k]).max(0.));
            size = size.hypot(s.max[k] - s.min[k]);
        }
        size * c.fx.max(c.fy) / d.max(1e-9)
    };
    let mut frontier = BTreeSet::new();
    let mut heap = BinaryHeap::new();
    let mut points = 0;
    if visible(h.root)? {
        points = u64::from(m.shards[h.root].count);
        if !fits(points, 1) {
            return Err(Error::Limit);
        }
        frontier.insert(h.root);
        heap.push(Item(score(h.root), h.root));
    }
    while let Some(Item(s, i)) = heap.pop() {
        if stop() {
            return Err(Error::Cancelled);
        }
        if s <= target_px || h.nodes[i].children.is_empty() {
            continue;
        }
        let mut children = Vec::new();
        for &j in &h.nodes[i].children {
            if visible(j)? {
                children.push(j);
            }
        }
        let next = points - u64::from(m.shards[i].count)
            + children
                .iter()
                .map(|&j| u64::from(m.shards[j].count))
                .sum::<u64>();
        if !fits(next, frontier.len() - 1 + children.len()) {
            continue;
        }
        frontier.remove(&i);
        points = next;
        for j in children {
            frontier.insert(j);
            heap.push(Item(score(j), j));
        }
    }
    Ok(shards::Selection {
        ids: frontier.into_iter().collect(),
        points,
        decoded_bytes: points * stride,
        estimated_gpu_bytes: cost(points),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint_frontier_with_budget() {
        let mk = |x: f64, count: u32| shards::Shard {
            bucket: [0; 3],
            min: [x, -1., 9.],
            max: [x + 2., 1., 11.],
            count,
            sha256: "a".repeat(64),
            bytes: u64::from(count) * 50,
        };
        let mut parent = mk(-2., 1);
        parent.max[0] = 2.;
        let m = shards::Manifest {
            version: 1,
            model_sha256: "b".repeat(64),
            degree: 0,
            step: 0.001,
            support_sigma: 4.,
            count: 5,
            shards: vec![mk(-2., 2), mk(0., 2), parent],
        };
        let h = Hierarchy {
            version: 1,
            package_sha256: "c".repeat(64),
            root: 2,
            original_points: 4,
            nodes: vec![
                Node {
                    children: vec![],
                    original_points: 2,
                },
                Node {
                    children: vec![],
                    original_points: 2,
                },
                Node {
                    children: vec![0, 1],
                    original_points: 4,
                },
            ],
        };
        let c = Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 100.,
            fy: 100.,
            cx: 50.,
            cy: 50.,
        };
        let p = shards::ViewPolicy {
            near: 0.1,
            far: 100.,
            pad_px: 2.,
            max_points: 4,
            max_shards: 4,
            max_decoded_bytes: 4096,
            estimated_gpu_bytes: 1 << 20,
        };
        assert_eq!(
            select(&m, &h, c, 100, 100, p, 1., || false).unwrap().ids,
            vec![0, 1]
        );
        assert_eq!(
            select(
                &m,
                &h,
                c,
                100,
                100,
                shards::ViewPolicy { max_points: 1, ..p },
                1.,
                || false
            )
            .unwrap()
            .ids,
            vec![2]
        );
    }
}
