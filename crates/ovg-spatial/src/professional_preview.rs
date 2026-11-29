//! Small deterministic GIS previews over explicitly supplied observations.
//! No project reads, persistent mutations, external services or survey claims.
use ovg_core::AppError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
fn bad() -> AppError {
    AppError::validation(
        "INVALID_PROFESSIONAL_PREVIEW",
        "invalid or unsupported preview input",
    )
}
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    x: f64,
    y: f64,
    value: f64,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    x: f64,
    y: f64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    from: usize,
    to: usize,
    cost: f64,
    #[serde(default)]
    blocked: bool,
}
#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Route {
        node_count: usize,
        edges: Vec<Edge>,
        start: usize,
        end: usize,
    },
    Statistics {
        crs: u32,
        samples: Vec<Sample>,
        distance_band: f64,
        area_m2: f64,
    },
    Transform {
        source_crs: u32,
        target_crs: u32,
        points: Vec<Point>,
    },
    Idw {
        crs: u32,
        samples: Vec<Sample>,
        targets: Vec<Point>,
        power: f64,
    },
}
fn bounded(v: f64, max: f64) -> bool {
    v.is_finite() && v.abs() <= max
}
fn planar(crs: u32) -> bool {
    // Preview accepts explicitly projected coordinates only. Mercator distances
    // are map-plane distances; no claim of true ground area or distance.
    crs == 3857 || matches!(crs, 3405 | 3406 | 5896 | 5897 | 5898 | 5899 | 9205..=9218)
}
fn distance(x: f64, y: f64, a: f64, b: f64) -> f64 {
    (x - a).hypot(y - b)
}
fn valid_samples(s: &[Sample]) -> bool {
    (2..=128).contains(&s.len())
        && s.iter().all(|p| {
            bounded(p.x, 30_000_000.) && bounded(p.y, 30_000_000.) && bounded(p.value, 1e9)
        })
}
fn route(n: usize, edges: Vec<Edge>, start: usize, end: usize) -> Result<Value, AppError> {
    if !(1..=256).contains(&n) || start >= n || end >= n || edges.len() > 1024 {
        return Err(bad());
    }
    let mut adjacency = vec![Vec::new(); n];
    let mut seen = BTreeSet::new();
    for e in edges {
        if e.from >= n
            || e.to >= n
            || e.from == e.to
            || !bounded(e.cost, 1e12)
            || e.cost < 0.
            || !seen.insert((e.from, e.to))
        {
            return Err(bad());
        }
        if !e.blocked {
            adjacency[e.from].push((e.to, e.cost));
        }
    }
    for a in &mut adjacency {
        a.sort_by_key(|e| e.0);
    }
    let mut dist = vec![f64::INFINITY; n];
    let mut prev = vec![None; n];
    let mut done = vec![false; n];
    dist[start] = 0.;
    for _ in 0..n {
        let u = (0..n)
            .filter(|i| !done[*i] && dist[*i].is_finite())
            .min_by(|a, b| dist[*a].total_cmp(&dist[*b]).then(a.cmp(b)));
        let Some(u) = u else { break };
        done[u] = true;
        if u == end {
            break;
        }
        for &(v, w) in &adjacency[u] {
            if !done[v] && dist[u] + w < dist[v] {
                dist[v] = dist[u] + w;
                prev[v] = Some(u);
            }
        }
    }
    if !dist[end].is_finite() {
        return Ok(json!({"reachable":false,"path":[],"cost":null,"directed":true}));
    }
    let mut path = vec![end];
    while *path.last().unwrap() != start {
        path.push(prev[*path.last().unwrap()].ok_or_else(bad)?);
    }
    path.reverse();
    Ok(json!({"reachable":true,"path":path,"cost":dist[end],"directed":true}))
}
fn statistics(crs: u32, s: Vec<Sample>, band: f64, area: f64) -> Result<Value, AppError> {
    if !planar(crs)
        || !valid_samples(&s)
        || !bounded(band, 1e7)
        || band <= 0.
        || !bounded(area, 1e15)
        || area < 0.01
    {
        return Err(bad());
    }
    let n = s.len();
    let mean = s.iter().map(|p| p.value).sum::<f64>() / n as f64;
    let variance = s.iter().map(|p| (p.value - mean).powi(2)).sum::<f64>();
    let mut weights = 0usize;
    let mut cross = 0.;
    let mut neighbors = vec![Vec::new(); n];
    for i in 0..n {
        for j in i + 1..n {
            if distance(s[i].x, s[i].y, s[j].x, s[j].y) <= band {
                weights += 2;
                cross += 2. * (s[i].value - mean) * (s[j].value - mean);
                neighbors[i].push(j);
                neighbors[j].push(i);
            }
        }
    }
    // Deterministic connected components of the distance-band graph, not DBSCAN.
    let mut labels = vec![0; n];
    let mut count = 0;
    for i in 0..n {
        if labels[i] != 0 {
            continue;
        }
        count += 1;
        labels[i] = count;
        let mut todo = vec![i];
        while let Some(v) = todo.pop() {
            for &j in &neighbors[v] {
                if labels[j] == 0 {
                    labels[j] = count;
                    todo.push(j);
                }
            }
        }
    }
    let moran = if variance > 0. && weights > 0 {
        Some(n as f64 / weights as f64 * cross / variance)
    } else {
        None
    };
    Ok(
        json!({"crs":crs,"count":n,"density_per_map_km2":n as f64*1e6/area,"mean":mean,
    "moran_i":moran,"weight_model":"symmetric_binary_distance_band","distance_band":band,
    "cluster_method":"distance_band_connected_components","cluster_labels":labels,"cluster_count":count,
    "area_basis":"user_supplied_projected_map_area","inference":"descriptive_only"}),
    )
}
fn estimate(
    samples: &[Sample],
    x: f64,
    y: f64,
    power: f64,
    skip: Option<usize>,
) -> Result<f64, AppError> {
    let mut nearest = f64::INFINITY;
    let mut exact = None;
    for (i, s) in samples.iter().enumerate() {
        if Some(i) == skip {
            continue;
        }
        let d = distance(x, y, s.x, s.y);
        if d == 0. {
            if exact.is_some_and(|v| v != s.value) {
                return Err(bad());
            }
            exact = Some(s.value);
        } else {
            nearest = nearest.min(d);
        }
    }
    if let Some(v) = exact {
        return Ok(v);
    }
    let mut weighted = 0.;
    let mut total = 0.;
    for (i, s) in samples.iter().enumerate() {
        if Some(i) == skip {
            continue;
        }
        let d = distance(x, y, s.x, s.y);
        let w = (nearest / d).powf(power);
        weighted += w * s.value;
        total += w;
    }
    let v = weighted / total;
    if !v.is_finite() {
        return Err(bad());
    }
    Ok(v)
}
fn idw(crs: u32, s: Vec<Sample>, targets: Vec<Point>, power: f64) -> Result<Value, AppError> {
    if !planar(crs)
        || !valid_samples(&s)
        || !(0.5..=4.).contains(&power)
        || targets.is_empty()
        || targets.len() > 128
        || targets
            .iter()
            .any(|p| !bounded(p.x, 30_000_000.) || !bounded(p.y, 30_000_000.))
    {
        return Err(bad());
    }
    // Reject duplicate sample positions: prevents ambiguous observations and
    // artificial leakage in leave-one-out cross-validation.
    for i in 0..s.len() {
        for j in i + 1..s.len() {
            if s[i].x == s[j].x && s[i].y == s[j].y {
                return Err(bad());
            }
        }
    }
    let values = targets
        .iter()
        .map(|p| Ok(json!({"x":p.x,"y":p.y,"value":estimate(&s,p.x,p.y,power,None)?})))
        .collect::<Result<Vec<_>, AppError>>()?;
    let mut sq = 0.;
    let mut abs = 0.;
    for (i, p) in s.iter().enumerate() {
        let e = estimate(&s, p.x, p.y, power, Some(i))? - p.value;
        sq += e * e;
        abs += e.abs();
    }
    Ok(
        json!({"crs":crs,"method":"idw","power":power,"predictions":values,"holdout":{"method":"leave_one_out","rmse":(sq/s.len() as f64).sqrt(),"mae":abs/s.len() as f64},
  "kriging_available":false,"uncertainty_surface_available":false,"distance_basis":"projected_map_units"}),
    )
}
fn transform(source: u32, target: u32, points: Vec<Point>) -> Result<Value, AppError> {
    use crate::{Coord2D, PortableTransformKernel, TransformBackend};
    if points.is_empty() || points.len() > 128 || source == 0 || target == 0 {
        return Err(bad());
    }
    let kernel = PortableTransformKernel::new();
    let transformed = points
        .iter()
        .map(|p| kernel.transform_point(source, target, Coord2D::new(p.x, p.y)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(
        json!({"source_crs":source,"target_crs":target,"points":transformed,"backend":kernel.backend_name(),
      "registry_version":ovg_core::crs::CRS_REGISTRY_VERSION,"reference_provenance":"not_supplied","axis_order":"x_y"}),
    )
}
pub fn preview(raw: &str) -> Result<Value, AppError> {
    if raw.len() > 16384 {
        return Err(bad());
    }
    match serde_json::from_str::<Request>(raw).map_err(|_| bad())? {
        Request::Route {
            node_count,
            edges,
            start,
            end,
        } => route(node_count, edges, start, end),
        Request::Statistics {
            crs,
            samples,
            distance_band,
            area_m2,
        } => statistics(crs, samples, distance_band, area_m2),
        Request::Transform {
            source_crs,
            target_crs,
            points,
        } => transform(source_crs, target_crs, points),
        Request::Idw {
            crs,
            samples,
            targets,
            power,
        } => idw(crs, samples, targets, power),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn run(v: Value) -> Result<Value, AppError> {
        preview(&v.to_string())
    }
    #[test]
    fn coordinate_preview_uses_existing_reference_kernel() {
        let v = json!({"operation":"transform","source_crs":4326,"target_crs":3857,"points":[{"x":0,"y":0},{"x":1,"y":0}]});
        let r = run(v.clone()).unwrap();
        assert!((r["points"][1]["x"].as_f64().unwrap() - 111319.49079327357).abs() < 1e-6);
        assert!(r["points"][0]["x"].as_f64().unwrap().abs() < 1e-6);
        let mut bad = v;
        bad.as_object_mut().unwrap().remove("source_crs");
        assert!(run(bad).is_err());
    }
    #[test]
    fn directed_route_and_restrictions() {
        let mut v = json!({"operation":"route","node_count":4,"start":0,"end":3,"edges":[{"from":0,"to":1,"cost":2},{"from":1,"to":3,"cost":3},{"from":0,"to":3,"cost":1,"blocked":true}]});
        let r = run(v.clone()).unwrap();
        assert_eq!(r["path"], json!([0, 1, 3]));
        assert_eq!(r["cost"], 5.);
        v["start"] = json!(3);
        v["end"] = json!(0);
        assert_eq!(run(v.clone()).unwrap()["reachable"], false);
        v["edges"][0]["cost"] = json!(-1);
        assert!(run(v).is_err());
    }
    #[test]
    fn independent_moran_density_and_clusters() {
        let mut v = json!({"operation":"statistics","crs":3405,"distance_band":1.1,"area_m2":1000000,"samples":[{"x":0,"y":0,"value":1},{"x":1,"y":0,"value":1},{"x":10,"y":0,"value":3},{"x":11,"y":0,"value":3}]});
        let r = run(v.clone()).unwrap();
        assert_eq!(r["moran_i"], 1.);
        assert_eq!(r["density_per_map_km2"], 4.);
        assert_eq!(r["cluster_labels"], json!([1, 1, 2, 2]));
        v["crs"] = json!(4326);
        assert!(run(v).is_err());
    }
    #[test]
    fn idw_midpoint_holdout_and_duplicate_guard() {
        let mut v = json!({"operation":"idw","crs":3405,"power":2,"samples":[{"x":0,"y":0,"value":10},{"x":2,"y":0,"value":20}],"targets":[{"x":1,"y":0},{"x":0,"y":0}]});
        let r = run(v.clone()).unwrap();
        assert_eq!(r["predictions"][0]["value"], 15.);
        assert_eq!(r["predictions"][1]["value"], 10.);
        assert_eq!(r["holdout"]["rmse"], 10.);
        v["samples"][1]["x"] = json!(0);
        assert!(run(v).is_err());
    }
}
