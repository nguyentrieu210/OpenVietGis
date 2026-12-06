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
/// One observation in planar coordinates (also the input of the SPEC 095 processing grids).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub x: f64,
    pub y: f64,
    pub value: f64,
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
        #[serde(default)]
        permutations: Option<u32>,
        #[serde(default)]
        seed: Option<u32>,
    },
    Transform {
        source_crs: u32,
        target_crs: u32,
        points: Vec<Point>,
    },
    Kriging {
        crs: u32,
        samples: Vec<Sample>,
        targets: Vec<Point>,
        range: f64,
        partial_sill: f64,
        nugget: f64,
    },
    KrigingSurface {
        crs: u32,
        samples: Vec<Sample>,
        bounds: [f64; 4],
        width: usize,
        height: usize,
    },
    RasterWarp {
        target_crs: u32,
        control_points: Vec<[f64; 4]>,
        source: RasterSource,
        bounds: [f64; 4],
        width: usize,
        height: usize,
        resampling: Resampling,
    },
    PrecisionSketch {
        crs: u32,
        origin: [f64; 2],
        steps: Vec<SketchStep>,
    },
    AffineFit {
        target_crs: u32,
        control_points: Vec<[f64; 4]>,
        targets: Vec<[f64; 2]>,
    },
    Idw {
        crs: u32,
        samples: Vec<Sample>,
        targets: Vec<Point>,
        power: f64,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RasterSource {
    width: usize,
    height: usize,
    values: Vec<Option<f64>>,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Resampling {
    Nearest,
    Bilinear,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum SketchStep {
    Coordinate { point: [f64; 2] },
    Polar { distance: f64, bearing_deg: f64 },
    Relative { distance: f64, deflection_deg: f64 },
    Undo,
    Redo,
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
    (2..=128).contains(&s.len()) && bounded_samples(s)
}
fn bounded_samples(s: &[Sample]) -> bool {
    s.iter()
        .all(|p| bounded(p.x, 30_000_000.) && bounded(p.y, 30_000_000.) && bounded(p.value, 1e9))
}
/// Duplicate positions make observations ambiguous and leak into leave-one-out checks.
fn distinct(s: &[Sample]) -> bool {
    (0..s.len()).all(|i| (i + 1..s.len()).all(|j| s[i].x != s[j].x || s[i].y != s[j].y))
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
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TravelDirection {
    Both,
    Forward,
    Reverse,
    Closed,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadDirection {
    pub feature_id: String,
    pub direction: TravelDirection,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurnRestriction {
    pub from_feature: String,
    pub via: [f64; 2],
    pub to_feature: String,
}
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutingRules {
    #[serde(default)]
    pub directions: Vec<RoadDirection>,
    #[serde(default)]
    pub prohibited_turns: Vec<TurnRestriction>,
}
/// Dijkstra on incoming directed-edge states. A node alone is insufficient
/// when the legal outgoing edges depend on how the junction was reached.
fn turn_route(
    n: usize,
    edges: &[Edge],
    start: usize,
    end: usize,
    forbidden: &BTreeSet<(usize, usize)>,
) -> Result<Value, AppError> {
    if n == 0 || n > 256 || start >= n || end >= n || edges.len() > 1024 {
        return Err(bad());
    }
    let sentinel = edges.len();
    let mut adjacency = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        if e.from >= n || e.to >= n || e.from == e.to || !bounded(e.cost, 1e12) || e.cost < 0. {
            return Err(bad());
        }
        if !e.blocked {
            adjacency[e.from].push(i);
        }
    }
    let mut dist = vec![f64::INFINITY; sentinel + 1];
    let mut prev = vec![None; sentinel + 1];
    let mut done = vec![false; sentinel + 1];
    dist[sentinel] = 0.;
    for _ in 0..=sentinel {
        let Some(u) = (0..=sentinel)
            .filter(|i| !done[*i] && dist[*i].is_finite())
            .min_by(|a, b| dist[*a].total_cmp(&dist[*b]).then(a.cmp(b)))
        else {
            break;
        };
        done[u] = true;
        let at = if u == sentinel { start } else { edges[u].to };
        if at == end {
            let mut path = vec![at];
            let mut cur = u;
            while cur != sentinel {
                path.push(edges[cur].from);
                cur = prev[cur].ok_or_else(bad)?;
            }
            path.reverse();
            return Ok(json!({"reachable":true,"path":path,"cost":dist[u]}));
        }
        for &v in &adjacency[at] {
            if !done[v] && !forbidden.contains(&(u, v)) && dist[u] + edges[v].cost < dist[v] {
                dist[v] = dist[u] + edges[v].cost;
                prev[v] = Some(u);
            }
        }
    }
    Ok(json!({"reachable":false,"path":[],"cost":null}))
}
/// Build a bounded, bidirectional graph from explicitly noded projected lines.
/// Only identical vertices connect. Crossings without a common vertex do not
/// connect, and no direction or turn restrictions are inferred.
pub fn network_preview(
    lines: &Value,
    start: [f64; 2],
    end: [f64; 2],
    tolerance: f64,
) -> Result<Value, AppError> {
    network_preview_with_rules(lines, start, end, tolerance, &RoutingRules::default())
}
pub fn network_preview_with_rules(
    lines: &Value,
    start: [f64; 2],
    end: [f64; 2],
    tolerance: f64,
    rules: &RoutingRules,
) -> Result<Value, AppError> {
    let rows = lines.as_array().ok_or_else(bad)?;
    if rules.directions.len() > 128 || rules.prohibited_turns.len() > 128 {
        return Err(bad());
    }
    let mut directions = std::collections::BTreeMap::new();
    for d in &rules.directions {
        if directions
            .insert(d.feature_id.as_str(), d.direction)
            .is_some()
        {
            return Err(bad());
        }
    }
    let mut undirected = BTreeSet::new();
    if rows.is_empty()
        || rows.len() > 128
        || !(0.001..=1000.).contains(&tolerance)
        || start.iter().chain(&end).any(|v| !bounded(*v, 20_037_509.))
    {
        return Err(bad());
    }
    let mut nodes: Vec<[f64; 2]> = Vec::new();
    let mut edge_sources = std::collections::BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut positions = 0;
    for row in rows {
        let id = row["feature_id"].as_str().ok_or_else(bad)?;
        if id.is_empty() || id.len() > 128 || !ids.insert(id) {
            return Err(bad());
        }
        let g = &row["geometry"];
        if g["type"] != "LineString" {
            return Err(bad());
        }
        let pts: Vec<[f64; 2]> =
            serde_json::from_value(g["coordinates"].clone()).map_err(|_| bad())?;
        positions += pts.len();
        if pts.len() < 2
            || positions > 1024
            || pts.iter().flatten().any(|v| !bounded(*v, 20_037_509.))
        {
            return Err(bad());
        }
        let mut prev: Option<usize> = None;
        for pt in pts {
            let idx = match nodes.iter().position(|p| *p == pt) {
                Some(i) => i,
                None => {
                    if nodes.len() >= 256 {
                        return Err(bad());
                    }
                    nodes.push(pt);
                    nodes.len() - 1
                }
            };
            if let Some(p) = prev {
                if p == idx {
                    return Err(bad());
                }
                // Duplicate overlapping edges are ambiguous: refuse instead of
                // silently choosing which source feature is traversed.
                if !undirected.insert((p.min(idx), p.max(idx))) {
                    return Err(bad());
                }
                let direction = directions.get(id).copied().unwrap_or(TravelDirection::Both);
                if matches!(direction, TravelDirection::Both | TravelDirection::Forward) {
                    edge_sources.insert((p, idx), id);
                }
                if matches!(direction, TravelDirection::Both | TravelDirection::Reverse) {
                    edge_sources.insert((idx, p), id);
                }
            }
            prev = Some(idx);
        }
    }
    if directions.keys().any(|id| !ids.contains(id)) || edge_sources.len() > 1024 {
        return Err(bad());
    }
    let nearest = |p: [f64; 2]| {
        nodes
            .iter()
            .enumerate()
            .map(|(i, q)| (i, distance(p[0], p[1], q[0], q[1])))
            .filter(|(_, d)| *d <= tolerance)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .ok_or_else(bad)
    };
    let (a, da) = nearest(start)?;
    let (b, db) = nearest(end)?;
    let edges: Vec<Edge> = edge_sources
        .keys()
        .map(|&(from, to)| Edge {
            from,
            to,
            cost: distance(nodes[from][0], nodes[from][1], nodes[to][0], nodes[to][1]),
            blocked: false,
        })
        .collect();
    let mut forbidden = BTreeSet::new();
    let mut seen_turns = BTreeSet::new();
    for t in &rules.prohibited_turns {
        if t.from_feature == t.to_feature
            || !ids.contains(t.from_feature.as_str())
            || !ids.contains(t.to_feature.as_str())
        {
            return Err(bad());
        }
        let via = nodes.iter().position(|p| *p == t.via).ok_or_else(bad)?;
        if !seen_turns.insert((t.from_feature.as_str(), via, t.to_feature.as_str())) {
            return Err(bad());
        }
        let incoming = edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.to == via && edge_sources[&(e.from, e.to)] == t.from_feature)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let outgoing = edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from == via && edge_sources[&(e.from, e.to)] == t.to_feature)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if incoming.is_empty() || outgoing.is_empty() {
            return Err(bad());
        }
        for i in &incoming {
            for j in &outgoing {
                forbidden.insert((*i, *j));
            }
        }
        if forbidden.len() > 16384 {
            return Err(bad());
        }
    }
    let result = turn_route(nodes.len(), &edges, a, b, &forbidden)?;
    let path: Vec<usize> = serde_json::from_value(result["path"].clone()).map_err(|_| bad())?;
    let coordinates = path.iter().map(|i| nodes[*i]).collect::<Vec<_>>();
    let features = path
        .windows(2)
        .map(|p| edge_sources[&(p[0], p[1])])
        .collect::<Vec<_>>();
    // Export uses the same qualified portable CRS kernel as Core. Keep the
    // projected preview separate from RFC7946 longitude/latitude coordinates.
    use crate::{Coord2D, PortableTransformKernel, TransformBackend};
    let export_geojson = if coordinates.len() >= 2 {
        let kernel = PortableTransformKernel::new();
        let lonlat = coordinates
            .iter()
            .map(|p| {
                let q = kernel.transform_point(3857, 4326, Coord2D::new(p[0], p[1]))?;
                Ok::<_, AppError>([q.x, q.y])
            })
            .collect::<Result<Vec<_>, _>>()?;
        if lonlat.windows(2).any(|p| (p[0][0] - p[1][0]).abs() > 180.) {
            return Err(bad());
        }
        json!({"type":"FeatureCollection","features":[{"type":"Feature",
            "geometry":{"type":"LineString","coordinates":lonlat},
            "properties":{"cost_map_units":result["cost"],"network_model":"explicit_shared_vertices",
            "direction_rule_count":rules.directions.len(),"prohibited_turn_count":rules.prohibited_turns.len()}}]})
    } else {
        Value::Null
    };
    Ok(
        json!({"reachable":result["reachable"],"cost_map_units":result["cost"],"crs":3857,
      "start_snap_distance":da,"end_snap_distance":db,"node_count":nodes.len(),
      "geometry":if coordinates.len()>=2{json!({"type":"LineString","coordinates":coordinates})}else{Value::Null},
      "traversed_feature_ids":features,"network_model":if rules.directions.is_empty(){"bidirectional_explicit_shared_vertices"}else{"explicit_direction_shared_vertices"},
      "distance_basis":"web_mercator_map_units_not_ground_distance","turn_restrictions_applied":!rules.prohibited_turns.is_empty(),"direction_rule_count":rules.directions.len(),"prohibited_turn_count":rules.prohibited_turns.len(),"export_geojson":export_geojson,"effect":"preview_only"}),
    )
}
fn statistics(
    crs: u32,
    s: Vec<Sample>,
    band: f64,
    area: f64,
    permutations: Option<u32>,
    seed: Option<u32>,
) -> Result<Value, AppError> {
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
    let permutation_test = match (permutations, seed) {
        (None, None) => Value::Null,
        (Some(k), Some(seed)) if (19..=999).contains(&k) && seed != 0 => {
            let observed = moran.ok_or_else(bad)?;
            // Fixed xorshift32 and rejection sampling for reproducible Fisher-Yates.
            let mut state = seed;
            let mut uniform = |bound: u32| {
                let limit = u32::MAX - u32::MAX % bound;
                loop {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    if state <= limit {
                        return (state - 1) % bound;
                    }
                }
            };
            let centered = s.iter().map(|p| p.value - mean).collect::<Vec<_>>();
            let expected = -1. / (n - 1) as f64;
            let mut extreme = 0;
            for _ in 0..k {
                let mut shuffled = centered.clone();
                for i in (1..n).rev() {
                    let j = uniform((i + 1) as u32) as usize;
                    shuffled.swap(i, j);
                }
                let c = (0..n)
                    .map(|i| {
                        neighbors[i]
                            .iter()
                            .map(|&j| shuffled[i] * shuffled[j])
                            .sum::<f64>()
                    })
                    .sum::<f64>();
                let v = n as f64 / weights as f64 * c / variance;
                if (v - expected).abs() + 1e-12 >= (observed - expected).abs() {
                    extreme += 1;
                }
            }
            json!({"method":"two_sided_random_label_permutation","seed":seed,"permutations":k,
              "expected_moran_i":expected,"extreme_count":extreme,"pseudo_p_value":(extreme+1) as f64/(k+1) as f64,
              "assumption":"exchangeable_labels_fixed_graph"})
        }
        _ => return Err(bad()),
    };
    Ok(
        json!({"crs":crs,"count":n,"density_per_map_km2":n as f64*1e6/area,"mean":mean,
    "moran_i":moran,"weight_model":"symmetric_binary_distance_band","distance_band":band,
    "cluster_method":"distance_band_connected_components","cluster_labels":labels,"cluster_count":count,
    "area_basis":"user_supplied_projected_map_area","inference":if permutation_test.is_null(){"descriptive_only"}else{"conditional_random_label_test"},"permutation_test":permutation_test}),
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
    if !distinct(&s) {
        return Err(bad());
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
/// Center/scale source axes before fitting. Unlike the existing WGS84
/// vector workbench this reports a projected GCP model, not a warped raster.
struct AffineModel {
    source_center: [f64; 2],
    source_scale: [f64; 2],
    target_center: [f64; 2],
    matrix: [[f64; 2]; 2],
}
impl AffineModel {
    fn forward(&self, x: f64, y: f64) -> [f64; 2] {
        let [[a, b], [c, d]] = self.matrix;
        let u = (x - self.source_center[0]) / self.source_scale[0];
        let v = (y - self.source_center[1]) / self.source_scale[1];
        [
            self.target_center[0] + a * u + b * v,
            self.target_center[1] + c * u + d * v,
        ]
    }
    fn inverse(&self, x: f64, y: f64) -> [f64; 2] {
        let [[a, b], [c, d]] = self.matrix;
        let det = a * d - b * c;
        let u = x - self.target_center[0];
        let v = y - self.target_center[1];
        [
            self.source_center[0] + self.source_scale[0] * (d * u - b * v) / det,
            self.source_center[1] + self.source_scale[1] * (a * v - c * u) / det,
        ]
    }
    fn residuals(&self, g: &[[f64; 4]]) -> Result<(Vec<f64>, f64), AppError> {
        let r = g
            .iter()
            .map(|p| {
                let q = self.forward(p[0], p[1]);
                distance(q[0], q[1], p[2], p[3])
            })
            .collect::<Vec<_>>();
        let rms = (r.iter().map(|r| r * r).sum::<f64>() / g.len() as f64).sqrt();
        if !rms.is_finite() {
            return Err(bad());
        }
        Ok((r, rms))
    }
}
fn fit_affine(crs: u32, g: &[[f64; 4]]) -> Result<AffineModel, AppError> {
    if !planar(crs)
        || !(3..=32).contains(&g.len())
        || g.iter().flatten().any(|x| !bounded(*x, 30_000_000.))
    {
        return Err(bad());
    }
    for i in 0..g.len() {
        for j in i + 1..g.len() {
            if g[i][..2] == g[j][..2] {
                return Err(bad());
            }
        }
    }
    let n = g.len() as f64;
    let mean = |k| g.iter().map(|p| p[k]).sum::<f64>() / n;
    let (mx, my, mu, mv) = (mean(0), mean(1), mean(2), mean(3));
    let sx = g.iter().map(|p| (p[0] - mx).abs()).fold(0., f64::max);
    let sy = g.iter().map(|p| (p[1] - my).abs()).fold(0., f64::max);
    if sx == 0. || sy == 0. {
        return Err(bad());
    }
    let (mut xx, mut xy, mut yy, mut xu, mut yu, mut xv, mut yv) = (0., 0., 0., 0., 0., 0., 0.);
    for [x, y, u, v] in g {
        let a = (x - mx) / sx;
        let b = (y - my) / sy;
        xx += a * a;
        xy += a * b;
        yy += b * b;
        xu += a * (u - mu);
        yu += b * (u - mu);
        xv += a * (v - mv);
        yv += b * (v - mv);
    }
    let det = xx * yy - xy * xy;
    if det <= 1e-10 * xx * yy {
        return Err(bad());
    }
    let (a, b, c, d) = (
        (yy * xu - xy * yu) / det,
        (xx * yu - xy * xu) / det,
        (yy * xv - xy * yv) / det,
        (xx * yv - xy * xv) / det,
    );
    let scale = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
    if scale == 0. || !scale.is_finite() || (a * d - b * c).abs() <= 1e-10 * scale * scale {
        return Err(bad());
    }
    let model = AffineModel {
        source_center: [mx, my],
        source_scale: [sx, sy],
        target_center: [mu, mv],
        matrix: [[a, b], [c, d]],
    };
    Ok(model)
}
fn affine_fit(crs: u32, g: Vec<[f64; 4]>, targets: Vec<[f64; 2]>) -> Result<Value, AppError> {
    if targets.len() > 128 || targets.iter().flatten().any(|x| !bounded(*x, 30_000_000.)) {
        return Err(bad());
    }
    let model = fit_affine(crs, &g)?;
    let (residuals, rms) = model.residuals(&g)?;
    let points = targets
        .iter()
        .map(|p| model.forward(p[0], p[1]))
        .collect::<Vec<_>>();
    if points.iter().flatten().any(|p| !bounded(*p, 30_000_000.)) {
        return Err(bad());
    }
    Ok(
        json!({"target_crs":crs,"method":"affine_least_squares","source_center":model.source_center,"source_scale":model.source_scale,
 "target_center":model.target_center,"normalized_matrix":model.matrix,"residuals_map_units":residuals,"rmse_map_units":rms,"points":points,"warp_available":false}),
    )
}
/// Source pixel coordinates use corners, with (0,0) at the upper left;
/// source cell centers are (column+0.5,row+0.5). Null is NoData. Bilinear
/// clamps at source edges and propagates NoData for nonzero-weight neighbors.
fn raster_sample(src: &RasterSource, x: f64, y: f64, method: Resampling) -> Option<f64> {
    if !x.is_finite()
        || !y.is_finite()
        || x < 0.
        || y < 0.
        || x >= src.width as f64
        || y >= src.height as f64
    {
        return None;
    }
    let at = |x: usize, y: usize| src.values[y * src.width + x];
    match method {
        Resampling::Nearest => at(x.floor() as usize, y.floor() as usize),
        Resampling::Bilinear => {
            let x = (x - 0.5).clamp(0., (src.width - 1) as f64);
            let y = (y - 0.5).clamp(0., (src.height - 1) as f64);
            let (i, j) = (x.floor() as usize, y.floor() as usize);
            let (u, v) = (x - i as f64, y - j as f64);
            let (i1, j1) = ((i + 1).min(src.width - 1), (j + 1).min(src.height - 1));
            let mut out = 0.;
            for (col, row, w) in [
                (i, j, (1. - u) * (1. - v)),
                (i1, j, u * (1. - v)),
                (i, j1, (1. - u) * v),
                (i1, j1, u * v),
            ] {
                if w > 0. {
                    out += w * at(col, row)?;
                }
            }
            Some(out)
        }
    }
}
fn raster_warp(
    crs: u32,
    g: Vec<[f64; 4]>,
    src: RasterSource,
    bounds: [f64; 4],
    width: usize,
    height: usize,
    method: Resampling,
) -> Result<Value, AppError> {
    let [xmin, ymin, xmax, ymax] = bounds;
    if !(1..=32).contains(&src.width)
        || !(1..=32).contains(&src.height)
        || src.values.len() != src.width * src.height
        || src.values.iter().flatten().any(|v| !bounded(*v, 1e12))
        || !src.values.iter().any(Option::is_some)
        || !(1..=32).contains(&width)
        || !(1..=32).contains(&height)
        || bounds.iter().any(|v| !bounded(*v, 30_000_000.))
        || xmax <= xmin
        || ymax <= ymin
        || (crs == 3857 && bounds.iter().any(|v| v.abs() > 20_037_508.342789244))
        || g.iter()
            .any(|p| p[0] < 0. || p[1] < 0. || p[0] > src.width as f64 || p[1] > src.height as f64)
    {
        return Err(bad());
    }
    let dx = (xmax - xmin) / width as f64;
    let dy = (ymax - ymin) / height as f64;
    if dx < 0.001 || dy < 0.001 {
        return Err(bad());
    }
    let model = fit_affine(crs, &g)?;
    let (residuals, rms) = model.residuals(&g)?;
    let mut values = Vec::with_capacity(width * height);
    for row in 0..height {
        for col in 0..width {
            let [x, y] = model.inverse(
                xmin + (col as f64 + 0.5) * dx,
                ymax - (row as f64 + 0.5) * dy,
            );
            values.push(raster_sample(&src, x, y, method));
        }
    }
    let valid = values.iter().filter(|v| v.is_some()).count();
    if valid == 0 {
        return Err(bad());
    }
    Ok(
        json!({"schema":"openvietgis.affine.raster.v1","crs":crs,"method":"affine_inverse_warp",
 "resampling":match method{Resampling::Nearest=>"nearest",Resampling::Bilinear=>"bilinear"},
 "source_pixel_coordinates":"upper_left_corner_xy","residuals_map_units":residuals,"rmse_map_units":rms,
 "model":{"source_center":model.source_center,"source_scale":model.source_scale,"target_center":model.target_center,"normalized_matrix":model.matrix},
 "grid":{"width":width,"height":height,"bounds":bounds,"pixel_size":[dx,dy],"row_order":"north_to_south","pixel_registration":"area","values":values,"nodata":null},
 "valid_cells":valid,"effect":"preview_only"}),
    )
}
/// Ordinary kriging with exponential covariance and explicit parameters.
/// Prediction variance is conditional on the supplied model, not a calibrated
/// confidence interval. The normalized covariance system uses Cholesky.
fn kriging(
    crs: u32,
    s: Vec<Sample>,
    targets: Vec<Point>,
    range: f64,
    sill: f64,
    nugget: f64,
) -> Result<Value, AppError> {
    if !planar(crs)
        || !valid_samples(&s)
        || s.len() > 32
        || targets.is_empty()
        || targets.len() > 64
        || !bounded(range, 1e7)
        || range < 0.001
        || !bounded(sill, 1e18)
        || sill < 1e-12
        || !bounded(nugget, 1e18)
        || nugget < 0.
        || targets
            .iter()
            .any(|p| !bounded(p.x, 30_000_000.) || !bounded(p.y, 30_000_000.))
    {
        return Err(bad());
    }
    if !distinct(&s) {
        return Err(bad());
    }
    let predict = kriging_predictor(&s, range, sill, nugget)?;
    let predictions = targets
        .into_iter()
        .map(|p| {
            let (v, var) = predict(p)?;
            Ok(json!({"x":p.x,"y":p.y,"value":v,"model_variance":var}))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let mut sq = 0.;
    let mut abs = 0.;
    for (i, p) in s.iter().enumerate() {
        let train = s
            .iter()
            .enumerate()
            .filter_map(|(j, s)| (i != j).then_some(*s))
            .collect::<Vec<_>>();
        let (v, _) = kriging_predictor(&train, range, sill, nugget)?(Point { x: p.x, y: p.y })?;
        let e = v - p.value;
        sq += e * e;
        abs += e.abs();
    }
    Ok(
        json!({"crs":crs,"method":"ordinary_kriging","model":{"covariance":"exponential","range":range,"partial_sill":sill,"nugget":nugget,"parameter_source":"user_supplied"},
 "predictions":predictions,"holdout":{"method":"leave_one_out","rmse":(sq/s.len() as f64).sqrt(),"mae":abs/s.len() as f64},"variance_basis":"latent_field_conditional_on_supplied_model","raster_export":false}),
    )
}
fn kriging_predictor(
    samples: &[Sample],
    range: f64,
    sill: f64,
    nugget: f64,
) -> Result<impl Fn(Point) -> Result<(f64, f64), AppError> + '_, AppError> {
    let total = sill + nugget;
    let fraction = sill / total;
    let cov = |a: &Sample, b: &Sample| fraction * (-distance(a.x, a.y, b.x, b.y) / range).exp();

    let n = samples.len();
    let mut l = vec![vec![0.; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let mut v = if i == j {
                1.
            } else {
                cov(&samples[i], &samples[j])
            };
            for k in 0..j {
                v -= l[i][k] * l[j][k];
            }
            if i == j {
                if !v.is_finite() || v <= 1e-12 {
                    return Err(bad());
                }
                l[i][j] = v.sqrt();
            } else {
                l[i][j] = v / l[j][j];
            }
        }
    }
    let solve = move |rhs: &[f64]| {
        let mut x = rhs.to_vec();
        for i in 0..n {
            for j in 0..i {
                x[i] -= l[i][j] * x[j];
            }
            x[i] /= l[i][i];
        }
        for i in (0..n).rev() {
            for j in i + 1..n {
                x[i] -= l[j][i] * x[j];
            }
            x[i] /= l[i][i];
        }
        x
    };
    let b = solve(&vec![1.; n]);
    let denom = b.iter().sum::<f64>();
    if !denom.is_finite() || denom <= 0. {
        return Err(bad());
    }
    Ok(move |p: Point| -> Result<(f64, f64), AppError> {
        let c = samples
            .iter()
            .map(|q| fraction * (-distance(p.x, p.y, q.x, q.y) / range).exp())
            .collect::<Vec<_>>();
        let a = solve(&c);
        let adjust = (1. - a.iter().sum::<f64>()) / denom;
        let w = a
            .iter()
            .zip(&b)
            .map(|(x, y)| x + adjust * y)
            .collect::<Vec<_>>();
        let val = w.iter().zip(samples).map(|(w, s)| w * s.value).sum::<f64>();
        // Predict latent field (diagonal observation includes nugget).
        let var = fraction - w.iter().zip(&c).map(|(w, c)| w * c).sum::<f64>() + adjust;
        if !val.is_finite() || !var.is_finite() || var < -1e-9 {
            return Err(bad());
        }
        Ok((val, var.max(0.) * total))
    })
}

// Deterministic bounded exponential semivariogram fit. Pairwise squared
// residuals are descriptive, not independent likelihood observations.
fn fit_variogram(s: &[Sample]) -> Result<(f64, f64, f64, f64), AppError> {
    if s.len() > 32 || !valid_samples(s) {
        return Err(bad());
    }
    fit_exponential(s, 1.)
}
/// `metres_per_unit` puts the 1 mm pair floor and the 10 000 km range cap in layer units.
fn fit_exponential(s: &[Sample], metres_per_unit: f64) -> Result<(f64, f64, f64, f64), AppError> {
    let (floor, cap) = (0.001 / metres_per_unit, 1e7 / metres_per_unit);
    if s.len() < 6 {
        return Err(bad());
    }
    let mut pairs = Vec::new();
    for i in 0..s.len() {
        for j in i + 1..s.len() {
            let d = distance(s[i].x, s[i].y, s[j].x, s[j].y);
            if d < floor {
                return Err(bad());
            }
            pairs.push((d, 0.5 * (s[i].value - s[j].value).powi(2)));
        }
    }
    let min = pairs.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let max = pairs.iter().map(|p| p.0).fold(0., f64::max);
    if max < min * 1.5 {
        return Err(bad());
    }
    let n = pairs.len() as f64;
    let mean = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    if mean < 1e-12 {
        return Err(bad());
    }
    let lo = (min / 3.).max(floor);
    let hi = (max * 3.).min(cap);
    if hi <= lo {
        return Err(bad());
    }
    let mut best: Option<(f64, f64, f64, f64)> = None;
    for i in 0..=48 {
        let range = lo * (hi / lo).powf(i as f64 / 48.);
        let (mut x, mut xx, mut xy) = (0., 0., 0.);
        for &(d, y) in &pairs {
            let z = -(-d / range).exp_m1();
            x += z;
            xx += z * z;
            xy += z * y;
        }
        let det = n * xx - x * x;
        if det <= 1e-12 * n * xx {
            continue;
        }
        let slope = (n * xy - x * n * mean) / det;
        let intercept = mean - slope * x / n;
        // Constrained least squares: interior and the nugget=0 boundary.
        // Reject pure nugget (no supported spatial covariance) instead of
        // inventing a spatially correlated surface.
        for (sill, nugget) in [(slope, intercept), (xy / xx, 0.)] {
            if sill < 1e-12 || nugget < 0. || !bounded(sill, 1e18) || !bounded(nugget, 1e18) {
                continue;
            }
            let error = pairs
                .iter()
                .map(|&(d, y)| (nugget + sill * (-(-d / range).exp_m1()) - y).powi(2))
                .sum::<f64>()
                / n;
            if error.is_finite() && best.is_none_or(|b| error < b.3) {
                best = Some((range, sill, nugget, error));
            }
        }
    }
    let best = best.ok_or_else(bad)?;
    let pure_nugget_mse = pairs.iter().map(|p| (p.1 - mean).powi(2)).sum::<f64>() / n;
    if best.3 >= pure_nugget_mse * (1. - 1e-9) {
        return Err(bad());
    }
    Ok(best)
}
fn kriging_surface(
    crs: u32,
    s: Vec<Sample>,
    bounds: [f64; 4],
    width: usize,
    height: usize,
) -> Result<Value, AppError> {
    let [xmin, ymin, xmax, ymax] = bounds;
    if !planar(crs)
        || !(2..=32).contains(&width)
        || !(2..=32).contains(&height)
        || bounds.iter().any(|v| !bounded(*v, 30_000_000.))
        || xmax <= xmin
        || ymax <= ymin
    {
        return Err(bad());
    }
    if crs == 3857 && bounds.iter().any(|v| v.abs() > 20_037_508.342789244) {
        return Err(bad());
    }
    let dx = (xmax - xmin) / width as f64;
    let dy = (ymax - ymin) / height as f64;
    if dx < 0.001 || dy < 0.001 {
        return Err(bad());
    }
    // Require all input samples in the output extent. Cells outside their
    // convex hull are extrapolations; no datum transformation is performed.
    if s.iter()
        .any(|p| p.x < xmin || p.x > xmax || p.y < ymin || p.y > ymax)
    {
        return Err(bad());
    }
    let (range, sill, nugget, mse) = fit_variogram(&s)?;
    let predict = kriging_predictor(&s, range, sill, nugget)?;
    let mut values = Vec::with_capacity(width * height);
    let mut variances = Vec::with_capacity(width * height);
    for row in 0..height {
        for col in 0..width {
            let (v, var) = predict(Point {
                x: xmin + (col as f64 + 0.5) * dx,
                y: ymax - (row as f64 + 0.5) * dy,
            })?;
            values.push(v);
            variances.push(var);
        }
    }
    // Refit on every training subset, not on held-out observations.
    let mut sq = 0.;
    let mut abs = 0.;
    for (i, p) in s.iter().enumerate() {
        let train = s
            .iter()
            .enumerate()
            .filter_map(|(j, p)| (i != j).then_some(*p))
            .collect::<Vec<_>>();
        // Six-point minimum for the full fit, seven for refitted LOOCV.
        if train.len() < 6 {
            break;
        }
        let (r, si, nu, _) = fit_variogram(&train)?;
        let (v, _) = kriging_predictor(&train, r, si, nu)?(Point { x: p.x, y: p.y })?;
        sq += (v - p.value).powi(2);
        abs += (v - p.value).abs();
    }
    let holdout = if s.len() >= 7 {
        json!({"method":"leave_one_out_refitted","rmse":(sq/s.len() as f64).sqrt(),"mae":abs/s.len() as f64})
    } else {
        Value::Null
    };
    Ok(
        json!({"schema":"openvietgis.kriging.surface.v1","crs":crs,"method":"ordinary_kriging",
        "model":{"covariance":"exponential","range":range,"partial_sill":sill,"nugget":nugget,"parameter_source":"bounded_pairwise_least_squares","fit_rmse_semivariance":mse.sqrt()},
        "holdout":holdout,"variance_basis":"latent_field_conditional_on_fitted_model","grid":{"width":width,"height":height,"bounds":bounds,"pixel_size":[dx,dy],"row_order":"north_to_south","pixel_registration":"area","values":values,"model_variance":variances},"effect":"preview_only"}),
    )
}
/// SPEC 095 processing bounds for the promoted estimators (the preview keeps 128/32 samples).
pub const MAX_IDW_SAMPLES: usize = 5000;
pub const MAX_KRIGING_SAMPLES: usize = 256;
/// Largest |value| of a processing sample (the preview keeps 1e9): prices in VND fit, and
/// kriging variances (value²) still fit the 38-digit decimal output fields.
const MAX_SAMPLE_VALUE: f64 = 1e15;
fn invalid_samples(message: String) -> AppError {
    AppError::validation("INVALID_PARAMETERS", message)
}
/// Processing sample checks, each refusal naming its cause.
fn check_samples(tool: &str, s: &[Sample], min: usize, max: usize) -> Result<(), AppError> {
    let cause = if !(min..=max).contains(&s.len()) {
        format!(
            "{tool} needs {min} to {max} numeric samples, found {}",
            s.len()
        )
    } else if s.iter().any(|p| !bounded(p.value, MAX_SAMPLE_VALUE)) {
        format!("{tool} sample values must be between -1e15 and 1e15")
    } else if s
        .iter()
        .any(|p| !bounded(p.x, 30_000_000.) || !bounded(p.y, 30_000_000.))
    {
        format!("{tool} sample positions must be within 3e7 layer units of the origin")
    } else if !distinct(s) {
        format!("{tool} needs samples at distinct positions; two share one")
    } else {
        return Ok(());
    };
    Err(invalid_samples(cause))
}
/// IDW (the preview estimator) at each `[x, y]` target, for processing grids in layer units.
pub fn idw_values(
    samples: &[Sample],
    targets: &[[f64; 2]],
    power: f64,
) -> Result<Vec<f64>, AppError> {
    check_samples("idw", samples, 2, MAX_IDW_SAMPLES)?;
    if !(0.5..=4.).contains(&power) {
        return Err(invalid_samples(
            "idw power must be between 0.5 and 4".into(),
        ));
    }
    targets
        .iter()
        .map(|t| estimate(samples, t[0], t[1], power, None))
        .collect()
}
/// Ordinary kriging with the preview's fitted exponential variogram: `(value, model variance)`.
/// `metres_per_unit` scales the fit's metre bounds to the layer CRS (degrees for EPSG:4326).
pub fn kriging_values(
    samples: &[Sample],
    targets: &[[f64; 2]],
    metres_per_unit: f64,
) -> Result<Vec<(f64, f64)>, AppError> {
    check_samples("kriging", samples, 6, MAX_KRIGING_SAMPLES)?;
    // Fit on values scaled to a unit spread so the fit's absolute bounds hold at any magnitude;
    // the weights depend only on range and sill share, so predict with the original values.
    let (lo, hi) = samples
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.value), hi.max(p.value))
        });
    let spread = if hi > lo { hi - lo } else { 1. };
    let unit: Vec<Sample> = samples
        .iter()
        .map(|p| Sample {
            value: p.value / spread,
            ..*p
        })
        .collect();
    let fitted = || -> Result<Vec<(f64, f64)>, AppError> {
        let (range, sill, nugget, _) = fit_exponential(&unit, metres_per_unit)?;
        let scale = spread * spread;
        let predict = kriging_predictor(samples, range, sill * scale, nugget * scale)?;
        targets
            .iter()
            .map(|t| predict(Point { x: t[0], y: t[1] }))
            .collect()
    };
    fitted().map_err(|_| {
        invalid_samples(
            "kriging found no spatial structure to fit: samples must be at least 1 mm apart, \
             at varied distances, and their values must vary with distance"
                .into(),
        )
    })
}
/// Bounded draft replay, with north-clockwise grid bearing. Relative turn
/// uses the previous segment's grid bearing, positive clockwise. Never
/// silently snaps a constrained endpoint or changes a stored feature.
fn precision_sketch(crs: u32, origin: [f64; 2], steps: Vec<SketchStep>) -> Result<Value, AppError> {
    let limit = if crs == 3857 {
        20_037_508.342789244
    } else {
        30_000_000.
    };
    let valid = |p: [f64; 2]| p.iter().all(|v| bounded(*v, limit));
    if !planar(crs) || !valid(origin) || steps.len() > 128 {
        return Err(bad());
    }
    let mut points = vec![origin];
    let mut future = Vec::new();
    let bearing = |a: [f64; 2], b: [f64; 2]| {
        (b[0] - a[0])
            .atan2(b[1] - a[1])
            .to_degrees()
            .rem_euclid(360.)
    };
    let polar = |a: [f64; 2], d: f64, b: f64| -> Result<[f64; 2], AppError> {
        if !d.is_finite()
            || !(0.001..=1_000_000.).contains(&d)
            || !b.is_finite()
            || !(0.0..360.0).contains(&b)
        {
            return Err(bad());
        }
        let (sin, cos) = b.to_radians().sin_cos();
        // Exact cardinal directions avoid tiny floating residuals.
        let (sin, cos) = match b {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            _ => (sin, cos),
        };
        Ok([a[0] + d * sin, a[1] + d * cos])
    };
    for step in steps {
        let last = *points.last().unwrap();
        let next = match step {
            SketchStep::Undo => {
                if points.len() == 1 {
                    return Err(bad());
                }
                future.push(points.pop().unwrap());
                continue;
            }
            SketchStep::Redo => {
                let p = future.pop().ok_or_else(bad)?;
                points.push(p);
                continue;
            }
            SketchStep::Coordinate { point } => point,
            SketchStep::Polar {
                distance,
                bearing_deg,
            } => polar(last, distance, bearing_deg)?,
            SketchStep::Relative {
                distance,
                deflection_deg,
            } => {
                if points.len() < 2 || !bounded(deflection_deg, 180.) {
                    return Err(bad());
                }
                let b = bearing(points[points.len() - 2], last);
                polar(last, distance, (b + deflection_deg).rem_euclid(360.))?
            }
        };
        if !valid(next)
            || distance(last[0], last[1], next[0], next[1]) < 0.001
            || points.len() >= 129
        {
            return Err(bad());
        }
        points.push(next);
        future.clear();
    }
    let segments=points.windows(2).map(|p|json!({"length_map_units":distance(p[0][0],p[0][1],p[1][0],p[1][1]),"bearing_grid_deg":bearing(p[0],p[1])})).collect::<Vec<_>>();
    let total = segments
        .iter()
        .map(|s| s["length_map_units"].as_f64().unwrap())
        .sum::<f64>();
    let export = if crs == 3857 && points.len() >= 2 {
        use crate::{Coord2D, PortableTransformKernel, TransformBackend};
        let kernel = PortableTransformKernel::new();
        let coords = points
            .iter()
            .map(|p| {
                let q = kernel.transform_point(3857, 4326, Coord2D::new(p[0], p[1]))?;
                Ok::<_, AppError>([q.x, q.y])
            })
            .collect::<Result<Vec<_>, _>>()?;
        if coords.windows(2).any(|p| (p[1][0] - p[0][0]).abs() > 180.) {
            Value::Null
        } else {
            json!({"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"LineString","coordinates":coords},"properties":{"length_map_units":total}}]})
        }
    } else {
        Value::Null
    };
    Ok(
        json!({"schema":"openvietgis.precision.sketch.v1","crs":crs,"effect":"preview_only","points":points,
 "segments":segments,"length_map_units":total,"bearing_basis":"north_clockwise_grid","distance_basis":"projected_map_units_not_ground_distance",
 "can_undo":points.len()>1,"can_redo":!future.is_empty(),"export_geojson":export}),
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
            permutations,
            seed,
        } => statistics(crs, samples, distance_band, area_m2, permutations, seed),
        Request::Transform {
            source_crs,
            target_crs,
            points,
        } => transform(source_crs, target_crs, points),
        Request::Kriging {
            crs,
            samples,
            targets,
            range,
            partial_sill,
            nugget,
        } => kriging(crs, samples, targets, range, partial_sill, nugget),
        Request::KrigingSurface {
            crs,
            samples,
            bounds,
            width,
            height,
        } => kriging_surface(crs, samples, bounds, width, height),
        Request::RasterWarp {
            target_crs,
            control_points,
            source,
            bounds,
            width,
            height,
            resampling,
        } => raster_warp(
            target_crs,
            control_points,
            source,
            bounds,
            width,
            height,
            resampling,
        ),
        Request::PrecisionSketch { crs, origin, steps } => precision_sketch(crs, origin, steps),
        Request::AffineFit {
            target_crs,
            control_points,
            targets,
        } => affine_fit(target_crs, control_points, targets),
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
    fn wave1_independent_numerical_fixture() {
        let all: Value = serde_json::from_str(include_str!(
            "../../../fixtures/spec075/wave1-contributions.json"
        ))
        .unwrap();
        let mut cases = serde_json::Map::new();
        for id in ["PLG-005", "PLG-006", "PLG-007"] {
            let input = all
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["id"] == id)
                .unwrap()["sample"]
                .clone();
            let output = run(input.clone()).unwrap();
            cases.insert(id.into(), json!({"input":input,"output":output}));
        }
        if let Ok(path) = std::env::var("OVG075_NUMERICAL_FIXTURE_PATH") {
            std::fs::write(path, serde_json::to_vec(&cases).unwrap()).unwrap();
        }
    }
    #[test]
    fn moran_seeded_permutation_reference() {
        let raw = json!({"operation":"statistics","crs":3857,"samples":[{"x":0,"y":0,"value":1},{"x":1,"y":0,"value":1},{"x":10,"y":0,"value":3},{"x":11,"y":0,"value":3}],"distance_band":1.1,"area_m2":100,"permutations":99,"seed":12345});
        let r = run(raw.clone()).unwrap();
        assert_eq!(r["moran_i"], 1.);
        assert_eq!(r, run(raw.clone()).unwrap());
        let p = r["permutation_test"]["pseudo_p_value"].as_f64().unwrap();
        assert!((0.01..=1.).contains(&p));
        let mut invalid = raw;
        invalid["seed"] = json!(0);
        assert!(run(invalid).is_err());
    }
    #[test]
    fn network_turn_restriction_uses_incoming_edge_state() {
        let lines = json!([
          {"feature_id":"a","geometry":{"type":"LineString","coordinates":[[0,0],[1,0]]}},
          {"feature_id":"b","geometry":{"type":"LineString","coordinates":[[1,0],[2,0]]}},
          {"feature_id":"c","geometry":{"type":"LineString","coordinates":[[0,0],[0,1],[1,0]]}}
        ]);
        let rules:RoutingRules=serde_json::from_value(json!({"directions":[{"feature_id":"a","direction":"forward"},{"feature_id":"b","direction":"forward"},{"feature_id":"c","direction":"forward"}],
          "prohibited_turns":[{"from_feature":"a","via":[1,0],"to_feature":"b"}]})).unwrap();
        let r = network_preview_with_rules(&lines, [0., 0.], [2., 0.], 0.1, &rules).unwrap();
        let export = &r["export_geojson"];
        assert_eq!(export["type"], "FeatureCollection");
        assert_eq!(
            export["features"][0]["geometry"]["coordinates"][0],
            json!([0., 0.])
        );
        let lon = export["features"][0]["geometry"]["coordinates"][3][0]
            .as_f64()
            .unwrap();
        assert!((lon - 2. / 111319.49079327357).abs() < 1e-10);
        assert_eq!(r["traversed_feature_ids"], json!(["c", "c", "b"]));
        assert!((r["cost_map_units"].as_f64().unwrap() - (2. + 2f64.sqrt())).abs() < 1e-10);
        assert_eq!(
            network_preview_with_rules(&lines, [2., 0.], [0., 0.], 0.1, &rules).unwrap()
                ["reachable"],
            false
        );
        let invalid: RoutingRules = serde_json::from_value(
            json!({"directions":[{"feature_id":"missing","direction":"closed"}]}),
        )
        .unwrap();
        assert!(network_preview_with_rules(&lines, [0., 0.], [2., 0.], 0.1, &invalid).is_err());
    }
    #[test]
    fn network_reverse_closed_and_invalid_turn_contract() {
        let lines = json!([
            {"feature_id":"a","geometry":{"type":"LineString","coordinates":[[0,0],[1,0]]}},
            {"feature_id":"b","geometry":{"type":"LineString","coordinates":[[1,0],[2,0]]}}
        ]);
        let reverse: RoutingRules = serde_json::from_value(
            json!({"directions":[{"feature_id":"a","direction":"reverse"}]}),
        )
        .unwrap();
        assert_eq!(
            network_preview_with_rules(&lines, [0., 0.], [2., 0.], 0.1, &reverse).unwrap()
                ["reachable"],
            false
        );
        assert_eq!(
            network_preview_with_rules(&lines, [2., 0.], [0., 0.], 0.1, &reverse).unwrap()
                ["reachable"],
            true
        );
        let closed: RoutingRules =
            serde_json::from_value(json!({"directions":[{"feature_id":"b","direction":"closed"}]}))
                .unwrap();
        let r = network_preview_with_rules(&lines, [0., 0.], [2., 0.], 0.1, &closed).unwrap();
        assert_eq!(r["reachable"], false);
        assert!(r["export_geojson"].is_null());
        for v in [
            json!({"directions":[{"feature_id":"a","direction":"forward"},{"feature_id":"a","direction":"reverse"}]}),
            json!({"prohibited_turns":[{"from_feature":"a","via":[0,0],"to_feature":"b"}]}),
            json!({"directions":[{"feature_id":"b","direction":"closed"}],"prohibited_turns":[{"from_feature":"a","via":[1,0],"to_feature":"b"}]}),
        ] {
            let r: RoutingRules = serde_json::from_value(v).unwrap();
            assert!(network_preview_with_rules(&lines, [0., 0.], [2., 0.], 0.1, &r).is_err());
        }
    }
    #[test]
    fn network_shared_vertex_and_disconnected_crossing() {
        let lines = json!([
          {"feature_id":"a","geometry":{"type":"LineString","coordinates":[[0,0],[1,0],[2,0]]}},
          {"feature_id":"b","geometry":{"type":"LineString","coordinates":[[2,0],[2,3]]}},
          {"feature_id":"c","geometry":{"type":"LineString","coordinates":[[1,-1],[1,1]]}}
        ]);
        let r = network_preview(&lines, [0., 0.], [2., 3.], 0.1).unwrap();
        assert_eq!(r["cost_map_units"], 5.);
        assert_eq!(r["traversed_feature_ids"], json!(["a", "a", "b"]));
        assert_eq!(
            r["geometry"]["coordinates"],
            json!([[0., 0.], [1., 0.], [2., 0.], [2., 3.]])
        );
        assert_eq!(
            network_preview(&lines, [0., 0.], [1., 1.], 0.1).unwrap()["reachable"],
            false
        );
        assert!(network_preview(&lines, [50., 50.], [2., 3.], 0.1).is_err());
        let mut duplicate = lines.clone();
        duplicate.as_array_mut().unwrap().push(
            json!({"feature_id":"d","geometry":{"type":"LineString","coordinates":[[0,0],[1,0]]}}),
        );
        assert!(network_preview(&duplicate, [0., 0.], [2., 3.], 0.1).is_err());
    }
    #[test]
    fn fitted_surface_grid_contract_and_determinism() {
        let v = json!({"operation":"kriging_surface","crs":3857,"bounds":[0,0,30,20],"width":4,"height":3,
        "samples":[{"x":0,"y":0,"value":1},{"x":10,"y":0,"value":2},{"x":20,"y":0,"value":4},{"x":30,"y":0,"value":7},{"x":0,"y":20,"value":2},{"x":10,"y":20,"value":3},{"x":20,"y":20,"value":5},{"x":30,"y":20,"value":8}]});
        let r = run(v.clone()).unwrap();
        assert_eq!(r, run(v.clone()).unwrap());
        assert_eq!(r["grid"]["values"].as_array().unwrap().len(), 12);
        assert!(r["grid"]["model_variance"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x.as_f64().unwrap() >= 0.));
        assert!(r["holdout"]["rmse"].as_f64().unwrap().is_finite());
        assert_eq!(r["grid"]["row_order"], "north_to_south");
        let mut invalid = v;
        invalid["width"] = json!(33);
        assert!(run(invalid).is_err());
    }
    #[test]
    fn kriging_symmetric_oracle_and_exact_observation() {
        let v = json!({"operation":"kriging","crs":3405,"range":10,"partial_sill":2,"nugget":0,"samples":[{"x":0,"y":0,"value":10},{"x":2,"y":0,"value":20}],"targets":[{"x":1,"y":0},{"x":0,"y":0}]});
        let r = run(v.clone()).unwrap();
        assert!((r["predictions"][0]["value"].as_f64().unwrap() - 15.).abs() < 1e-9);
        let expected = 2. * (1.5 + 0.5 * (-0.2f64).exp() - 2. * (-0.1f64).exp());
        assert!((r["predictions"][0]["model_variance"].as_f64().unwrap() - expected).abs() < 1e-9);
        assert!(r["predictions"][1]["model_variance"].as_f64().unwrap() < 1e-9);
        assert!((r["holdout"]["rmse"].as_f64().unwrap() - 10.).abs() < 1e-9);
        let mut bad = v;
        bad["samples"][1]["x"] = json!(0);
        assert!(run(bad).is_err());
    }
    #[test]
    fn precision_sketch_exact_grid_locks_and_history() {
        let mut v = json!({"operation":"precision_sketch","crs":3857,"origin":[100,200],"steps":[{"kind":"polar","distance":10,"bearing_deg":90},{"kind":"relative","distance":20,"deflection_deg":-90},{"kind":"undo"}]});
        let r = run(v.clone()).unwrap();
        assert_eq!(r["points"], json!([[100., 200.], [110., 200.]]));
        assert_eq!(r["can_redo"], true);
        v["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"redo"}));
        let r = run(v.clone()).unwrap();
        assert_eq!(
            r["points"],
            json!([[100., 200.], [110., 200.], [110., 220.]])
        );
        assert_eq!(r["length_map_units"], 30.);
        assert_eq!(r["segments"][1]["bearing_grid_deg"], 0.);
        assert_eq!(r["export_geojson"]["type"], "FeatureCollection");
        v["steps"].as_array_mut().unwrap().extend([
            json!({"kind":"undo"}),
            json!({"kind":"coordinate","point":[110,210]}),
        ]);
        assert_eq!(run(v.clone()).unwrap()["can_redo"], false);
        v["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"redo"}));
        assert!(run(v).is_err());
    }
    #[test]
    fn precision_sketch_rejects_unresolved_and_out_of_domain_constraints() {
        let mut v = json!({"operation":"precision_sketch","crs":3857,"origin":[0,0],"steps":[]});
        for step in [
            json!({"kind":"undo"}),
            json!({"kind":"redo"}),
            json!({"kind":"relative","distance":1,"deflection_deg":90}),
            json!({"kind":"polar","distance":0,"bearing_deg":0}),
            json!({"kind":"polar","distance":1,"bearing_deg":360}),
            json!({"kind":"coordinate","point":[0,0]}),
            json!({"kind":"coordinate","point":[30000000,0]}),
        ] {
            v["steps"] = json!([step]);
            assert!(run(v.clone()).is_err());
        }
        v["crs"] = json!(4326);
        v["steps"] = json!([]);
        assert!(run(v).is_err());
    }
    #[test]
    fn raster_warp_export_fixture() {
        let all: Value = serde_json::from_str(include_str!(
            "../../../fixtures/spec075/wave1-contributions.json"
        ))
        .unwrap();
        let sample = &all
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == "PLG-008")
            .unwrap()["sample"];
        let output = run(sample.clone()).unwrap();
        assert_eq!(
            output["grid"]["values"],
            json!([null, 1., 2., null, null, 4.])
        );
        if let Ok(path) = std::env::var("OVG075_WARP_FIXTURE_PATH") {
            std::fs::write(path, serde_json::to_vec(&output).unwrap()).unwrap();
        }
    }
    #[test]
    fn raster_warp_identity_and_nodata() {
        let v = json!({"operation":"raster_warp","target_crs":3857,"control_points":[[0,0,100,240],[2,0,120,240],[0,2,100,220],[2,2,120,220]],"source":{"width":2,"height":2,"values":[1,2,null,4]},"bounds":[100,220,120,240],"width":2,"height":2,"resampling":"nearest"});
        let r = run(v.clone()).unwrap();
        assert_eq!(r["grid"]["values"], json!([1., 2., null, 4.]));
        assert_eq!(r["valid_cells"], 3);
        let mut outside = v.clone();
        outside["bounds"] = json!([90, 220, 120, 240]);
        outside["width"] = json!(3);
        assert_eq!(
            run(outside).unwrap()["grid"]["values"],
            json!([null, 1., 2., null, null, 4.])
        );
        let mut invalid = v;
        invalid["source"]["width"] = json!(33);
        assert!(run(invalid).is_err());
    }
    #[test]
    fn raster_warp_bilinear_and_rotation() {
        let mut v = json!({"operation":"raster_warp","target_crs":3857,"control_points":[[0,0,100,240],[2,0,120,240],[0,2,100,220]],"source":{"width":2,"height":2,"values":[0,10,20,30]},"bounds":[100,220,120,240],"width":1,"height":1,"resampling":"bilinear"});
        assert!(
            (run(v.clone()).unwrap()["grid"]["values"][0]
                .as_f64()
                .unwrap()
                - 15.)
                .abs()
                < 1e-9
        );
        v["control_points"] = json!([
            [0, 0, 100, 220],
            [2, 0, 100, 240],
            [0, 2, 120, 220],
            [2, 2, 120, 240]
        ]);
        v["width"] = json!(2);
        v["height"] = json!(2);
        v["resampling"] = json!("nearest");
        assert_eq!(
            run(v.clone()).unwrap()["grid"]["values"],
            json!([10., 30., 0., 20.])
        );
        v["control_points"] = json!([[0, 0, 100, 220], [1, 1, 110, 230], [2, 2, 120, 240]]);
        assert!(run(v).is_err());
    }
    #[test]
    fn affine_known_controls_and_degenerate_guard() {
        let v = json!({"operation":"affine_fit","target_crs":3405,"control_points":[[0,0,100,200],[10,0,120,190],[0,10,130,240],[10,10,150,230]],"targets":[[5,5]]});
        let r = run(v.clone()).unwrap();
        assert!((r["points"][0][0].as_f64().unwrap() - 125.).abs() < 1e-9);
        assert!((r["points"][0][1].as_f64().unwrap() - 215.).abs() < 1e-9);
        assert!(r["rmse_map_units"].as_f64().unwrap() < 1e-9);
        let mut bad = v;
        bad["control_points"] = json!([[0, 0, 100, 200], [1, 1, 101, 201], [2, 2, 102, 202]]);
        assert!(run(bad).is_err());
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
