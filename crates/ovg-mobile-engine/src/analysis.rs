//! SPEC 089 vector analysis for the bounded mobile/desktop profile. Web runs the same ids in
//! PostGIS (`ovg_storage::processing_jobs`); the shared parity fixture lives in `ovg-processing`.
//! Lengths, distances and tolerances are planar layer-CRS units. Outputs are single-part.
use crate::processing::{combined, poly, Input};
use crate::{AlgorithmId, Error};
use geo::algorithm::line_intersection::{line_intersection, LineIntersection};
use geo::{
    Area, BooleanOps, BoundingRect, Centroid, ChaikinSmoothing, ConvexHull, Coord, CoordsIter,
    Dbscan, Densify, Distance, Euclidean, Geometry, InterpolateLine, Intersects, Length,
    LineLocatePoint, LineString, MultiPoint, Point, Polygon, Rect, Simplify,
    TriangulateDelaunayUnconstrained, Validation,
};
use ovg_processing::sample_analysis::{self, SampleFeature, SampleRow};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) type Row = (Geometry<f64>, Value, Vec<String>, Vec<String>);
/// Same per-feature bound as the Web output guard (`ST_NPoints <= 4096`).
const MAX_PART_POINTS: f64 = 4096.0;

pub(crate) const fn handles(algorithm: AlgorithmId) -> bool {
    use AlgorithmId as A;
    matches!(
        algorithm,
        A::SymmetricDifference
            | A::MergeLayers
            | A::Centroids
            | A::ConvexHull
            | A::Simplify
            | A::Smooth
            | A::Densify
            | A::LineIntersections
            | A::CountPointsInPolygon
            | A::NearestNeighbour
            | A::PointsAlongLines
            | A::LocatePointsOnLines
            | A::Dbscan
            | A::Kmeans
            | A::Voronoi
            | A::Delaunay
            | A::DistanceMatrix
            | A::Hotspot
            | A::KdeHeatmap
            | A::Idw
            | A::Kriging
            | A::SplitByAttribute
            | A::TopologyCheck
    )
}

fn unsupported() -> Error {
    Error::Spatial("UNSUPPORTED_LOCAL_PROCESSING_PROFILE".into())
}

fn family(g: &Geometry<f64>) -> Option<&'static str> {
    match g {
        Geometry::Point(_) => Some("Point"),
        Geometry::LineString(_) => Some("LineString"),
        Geometry::Polygon(_) => Some("Polygon"),
        _ => None,
    }
}

/// One single-part family per layer, as on Web.
fn layer_family(gs: &[Geometry<f64>]) -> Result<Option<&'static str>, Error> {
    let Some(first) = gs.first() else {
        return Ok(None);
    };
    let first = family(first).ok_or_else(unsupported)?;
    if gs.iter().any(|g| family(g) != Some(first)) {
        return Err(unsupported());
    }
    Ok(Some(first))
}

fn line(g: &Geometry<f64>) -> Result<&LineString<f64>, Error> {
    match g {
        Geometry::LineString(l) => Ok(l),
        _ => Err(unsupported()),
    }
}

fn point(g: &Geometry<f64>) -> Result<Point<f64>, Error> {
    match g {
        Geometry::Point(p) => Ok(*p),
        _ => Err(unsupported()),
    }
}

/// Fixed decimals like the Web `round(x::numeric, 9)`, so decimal fields stay in bounds.
fn decimal(x: f64) -> f64 {
    (x * 1e9).round() / 1e9
}

/// Keep the original when a reshaped feature would be invalid (Web uses `ST_IsValid` alike).
fn valid_or_original(original: &Geometry<f64>, reshaped: Geometry<f64>) -> Geometry<f64> {
    if family(&reshaped) == family(original) && reshaped.coords_count() > 0 && reshaped.is_valid() {
        reshaped
    } else {
        original.clone()
    }
}

/// `ST_ChaikinSmoothing` for lines: ends are kept and their adjacent quarter points are skipped.
fn chaikin_line(mut l: LineString<f64>, iterations: usize) -> LineString<f64> {
    for _ in 0..iterations {
        let c = &l.0;
        let last = c.len() - 1;
        let mut out = vec![c[0]];
        for (k, w) in c.windows(2).enumerate() {
            let delta = (w[1] - w[0]) * 0.25;
            if k > 0 {
                out.push(w[0] + delta);
            }
            if k + 1 < last {
                out.push(w[1] - delta);
            }
        }
        out.push(c[last]);
        l = LineString(out);
    }
    l
}

fn perimeter_or_length(g: &Geometry<f64>) -> f64 {
    match g {
        Geometry::LineString(l) => Euclidean.length(l),
        Geometry::Polygon(p) => std::iter::once(p.exterior())
            .chain(p.interiors())
            .map(|r| Euclidean.length(r))
            .sum(),
        _ => 0.0,
    }
}

/// Clusters numbered 1..k by their smallest member feature id (byte order), as on Web.
fn renumber(input: &[Input], labels: &[Option<usize>]) -> Vec<Option<usize>> {
    let mut first: BTreeMap<usize, &str> = BTreeMap::new();
    for (row, label) in input.iter().zip(labels) {
        if let Some(label) = label {
            let id = first.entry(*label).or_insert(&row.id);
            if row.id.as_str() < *id {
                *id = &row.id;
            }
        }
    }
    let mut order: Vec<_> = first.into_iter().collect();
    order.sort_by(|a, b| a.1.cmp(b.1));
    let rank: BTreeMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(rank, (label, _))| (*label, rank + 1))
        .collect();
    labels.iter().map(|l| l.map(|l| rank[&l])).collect()
}

/// Voronoi cell of `p` clipped to the convex ring `clip`: Sutherland-Hodgman against the
/// bisector half-plane of every other site (equal to GEOS cells clipped to the same envelope).
fn voronoi_cell(p: Coord<f64>, sites: &[Coord<f64>], clip: Vec<Coord<f64>>) -> Vec<Coord<f64>> {
    let mut cell = clip;
    for &q in sites {
        if q == p || cell.is_empty() {
            continue;
        }
        // Inside when closer to p: (q - p) . (x - midpoint) <= 0, relative to the midpoint for precision.
        let (n, m) = (q - p, (p + q) / 2.0);
        let side = |x: Coord<f64>| n.x * (x.x - m.x) + n.y * (x.y - m.y);
        let mut out = Vec::with_capacity(cell.len() + 1);
        for (k, &a) in cell.iter().enumerate() {
            let b = cell[(k + 1) % cell.len()];
            let (sa, sb) = (side(a), side(b));
            if sa <= 0.0 {
                out.push(a);
            }
            if (sa < 0.0 && sb > 0.0) || (sa > 0.0 && sb < 0.0) {
                out.push(a + (b - a) * (sa / (sa - sb)));
            }
        }
        out.dedup();
        cell = out;
    }
    cell
}

/// Text of a scalar attribute, as PostgreSQL `->>` gives it for strings, numbers and booleans.
fn attribute_text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Shared sample tools (`ovg_processing::sample_analysis`) over feature centroids.
fn sample_rows(
    algorithm: AlgorithmId,
    epsg: u32,
    params: &Value,
    input: &[Input],
    a: &[Geometry<f64>],
) -> Result<Vec<Row>, Error> {
    let centres = a
        .iter()
        .map(|g| g.centroid().ok_or(Error::InvalidBatch))
        .collect::<Result<Vec<_>, _>>()?;
    let features: Vec<SampleFeature> = input
        .iter()
        .zip(&centres)
        .map(|(r, c)| SampleFeature {
            id: &r.id,
            attributes: &r.attributes,
            x: c.x(),
            y: c.y(),
        })
        .collect();
    let out = sample_analysis::run(algorithm, params, &features, epsg).map_err(|e| {
        if e.code() == "PROCESSING_LIMIT" {
            Error::Limit
        } else {
            Error::Spatial(e.to_string())
        }
    })?;
    Ok(out
        .into_iter()
        .map(|row| match row {
            SampleRow::Feature { index, mut fields } => {
                fields["input"] = input[index].attributes.clone();
                (
                    a[index].clone(),
                    fields,
                    vec![input[index].id.clone()],
                    vec![],
                )
            }
            SampleRow::Cell {
                bounds: [x0, y0, x1, y1],
                fields,
            } => {
                let cell = Rect::new((x0, y0), (x1, y1)).to_polygon();
                (Geometry::Polygon(cell), fields, vec![], vec![])
            }
        })
        .collect())
}

/// `ST_ClusterKMeans` of PostGIS 3.3–3.7 (`liblwgeom/lwkmeans.c`) for unweighted 2D points
/// without a max radius, step for step. Its start depends on input order, so points go in by
/// feature id (byte order) here and on Web, and both hosts reach the same partition.
fn kmeans(input: &[Input], points: &[Point<f64>], k: usize) -> Result<Vec<Option<usize>>, Error> {
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&x, &y| input[x].id.cmp(&input[y].id));
    let objs: Vec<Coord<f64>> = order.iter().map(|&i| points[i].0).collect();
    let dist = |p: Coord<f64>, q: Coord<f64>| {
        let (h, v) = (q.x - p.x, q.y - p.y);
        h * h + v * v
    };
    // Start: two distant points found greedily, then each next point farthest from those taken.
    let mut centers = vec![objs[0]; k];
    if k >= 2 {
        let (mut p1, mut p2, mut max) = (0, 0, -1.0);
        for (i, o) in objs.iter().enumerate().skip(1) {
            let (d1, d2) = (dist(*o, objs[p1]), dist(*o, objs[p2]));
            if d1 > max || d2 > max {
                if d1 > d2 {
                    (max, p2) = (d1, i);
                } else {
                    (max, p1) = (d2, i);
                }
            }
        }
        (centers[0], centers[1]) = (objs[p1], objs[p2]);
        let mut distances: Vec<f64> = objs.iter().map(|o| dist(*o, centers[0])).collect();
        (distances[p1], distances[p2]) = (-1.0, -1.0);
        for c in 2..k {
            let (mut candidate, mut max) = (0, f64::MIN);
            for (j, o) in objs.iter().enumerate() {
                if distances[j] < 0.0 {
                    continue;
                }
                distances[j] = distances[j].min(dist(*o, centers[c - 1]));
                if distances[j] > max {
                    (candidate, max) = (j, distances[j]);
                }
            }
            distances[candidate] = -1.0;
            centers[c] = objs[candidate];
        }
    }
    // Nearest centre, the first one on a tie; true when nothing moved.
    let assign = |centers: &[Coord<f64>], clusters: &mut [usize]| {
        let mut converged = true;
        for (o, cluster) in objs.iter().zip(clusters.iter_mut()) {
            let (mut best, mut best_distance) = (0, dist(*o, centers[0]));
            for (c, center) in centers.iter().enumerate().skip(1) {
                let d = dist(*o, *center);
                if d < best_distance {
                    (best, best_distance) = (c, d);
                }
            }
            converged &= *cluster == best;
            *cluster = best;
        }
        converged
    };
    // Cluster means; an empty cluster's centre becomes the origin, as in PostGIS.
    let means = |clusters: &[usize]| {
        let mut sums = vec![(0.0, 0.0, 0.0); k];
        for (o, &c) in objs.iter().zip(clusters) {
            sums[c] = (sums[c].0 + o.x, sums[c].1 + o.y, sums[c].2 + 1.0);
        }
        sums.into_iter()
            .map(|(x, y, m)| {
                if m > 0.0 {
                    Coord { x: x / m, y: y / m }
                } else {
                    Coord { x, y }
                }
            })
            .collect::<Vec<_>>()
    };
    let mut clusters = vec![0; objs.len()];
    assign(&centers, &mut clusters);
    centers = means(&clusters);
    for _ in 0..1000 {
        if assign(&centers, &mut clusters) {
            let mut labels = vec![None; points.len()];
            for (&i, c) in order.iter().zip(clusters) {
                labels[i] = Some(c);
            }
            return Ok(labels);
        }
        centers = means(&clusters);
    }
    Err(Error::Spatial("kmeans did not converge".into()))
}

/// Nearest overlay index by (distance, feature id).
fn nearest(g: &Geometry<f64>, b: &[Geometry<f64>], overlay: &[Input]) -> Option<(usize, f64)> {
    b.iter()
        .enumerate()
        .map(|(j, h)| (j, Euclidean.distance(g, h)))
        .min_by(|x, y| {
            x.1.total_cmp(&y.1)
                .then(overlay[x.0].id.cmp(&overlay[y.0].id))
        })
}

/// Each row goes to `emit` as soon as it exists, so the caller's row and byte limits stop a dense
/// run before it builds the whole output in memory.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub(crate) fn run(
    algorithm: AlgorithmId,
    epsg: u32,
    params: &Value,
    input: &[Input],
    a: &[Geometry<f64>],
    overlay: &[Input],
    b: &[Geometry<f64>],
    cancel: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(Row) -> Result<(), Error>,
) -> Result<(), Error> {
    use AlgorithmId as A;
    let (fa, fb) = (layer_family(a)?, layer_family(b)?);
    if !fa.is_some_and(|fa| algorithm.accepts_families(fa, fb)) {
        return Err(unsupported());
    }
    let number = |key: &str| params[key].as_f64().ok_or(Error::InvalidBatch);
    let id = |r: &Input| vec![r.id.clone()];
    for (i, g) in a.iter().enumerate() {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let r = &input[i];
        let keep = |g: Geometry<f64>| (g, r.attributes.clone(), id(r), vec![]);
        match algorithm {
            A::Centroids => {
                if let Some(p) = g.centroid() {
                    emit(keep(Geometry::Point(p)))?;
                }
            }
            A::ConvexHull => {
                let hull = g.convex_hull();
                if hull.unsigned_area() > 0.0 {
                    emit(keep(Geometry::Polygon(hull)))?;
                }
            }
            A::Simplify => {
                let tolerance = number("tolerance")?;
                let simplified = match g {
                    Geometry::LineString(l) => Geometry::LineString(l.simplify(tolerance)),
                    Geometry::Polygon(p) => Geometry::Polygon(p.simplify(tolerance)),
                    _ => return Err(unsupported()),
                };
                emit(keep(valid_or_original(g, simplified)))?;
            }
            A::Smooth => {
                let n = params["iterations"].as_u64().ok_or(Error::InvalidBatch)? as usize;
                let smooth = match g {
                    Geometry::LineString(l) => Geometry::LineString(chaikin_line(l.clone(), n)),
                    Geometry::Polygon(p) => Geometry::Polygon(p.chaikin_smoothing(n)),
                    _ => return Err(unsupported()),
                };
                emit(keep(valid_or_original(g, smooth)))?;
            }
            A::Densify => {
                let d = number("max_segment_length")?;
                // Refuse before allocating, with the same bound as the Web pre-check.
                if g.coords_count() as f64 + perimeter_or_length(g) / d > MAX_PART_POINTS {
                    return Err(Error::Limit);
                }
                emit(keep(match g {
                    Geometry::LineString(l) => Geometry::LineString(Euclidean.densify(l, d)),
                    Geometry::Polygon(p) => Geometry::Polygon(Euclidean.densify(p, d)),
                    _ => return Err(unsupported()),
                }))?;
            }
            A::PointsAlongLines => {
                let (d, l) = (number("distance")?, line(g)?);
                let length = Euclidean.length(l);
                if length / d >= MAX_PART_POINTS {
                    return Err(Error::Limit);
                }
                for k in 0..=(length / d).floor() as usize {
                    let along = k as f64 * d;
                    if let Some(p) =
                        Euclidean.point_at_ratio_from_start(l, (along / length).min(1.0))
                    {
                        let attributes =
                            json!({"input": r.attributes, "distance_along": decimal(along)});
                        emit((Geometry::Point(p), attributes, id(r), vec![]))?;
                    }
                }
            }
            A::CountPointsInPolygon => {
                let count = b.iter().filter(|h| g.intersects(*h)).count();
                let attributes = json!({"input": r.attributes, "point_count": count});
                emit((g.clone(), attributes, id(r), vec![]))?;
            }
            A::NearestNeighbour | A::LocatePointsOnLines => {
                let (j, distance) = nearest(g, b, overlay).ok_or(Error::InvalidBatch)?;
                let mut attributes = json!({
                    "input": r.attributes, "overlay": overlay[j].attributes, "distance": decimal(distance)
                });
                if algorithm == A::LocatePointsOnLines {
                    let l = line(&b[j])?;
                    let fraction = l.line_locate_point(&point(g)?).ok_or(Error::InvalidBatch)?;
                    attributes["measure"] = json!(decimal(fraction * Euclidean.length(l)));
                }
                emit((g.clone(), attributes, id(r), id(&overlay[j])))?;
            }
            A::LineIntersections => {
                let l = line(g)?;
                for (j, h) in b.iter().enumerate() {
                    if !g.intersects(h) {
                        continue;
                    }
                    let m = line(h)?;
                    // Web keeps only the point parts of ST_Intersection: shared stretches are
                    // line parts, and a touch on one (e.g. at its ends) is part of that line.
                    let mut overlaps = Vec::new();
                    for s in l.lines() {
                        for t in m.lines() {
                            if let Some(LineIntersection::Collinear { intersection }) =
                                line_intersection(s, t)
                            {
                                // A zigzag pair could otherwise hold every segment pair here.
                                if overlaps.len() >= MAX_PART_POINTS as usize {
                                    return Err(Error::Limit);
                                }
                                overlaps.push(intersection);
                            }
                        }
                    }
                    let mut points: Vec<Coord<f64>> = Vec::new();
                    for s in l.lines() {
                        for t in m.lines() {
                            if let Some(LineIntersection::SinglePoint { intersection, .. }) =
                                line_intersection(s, t)
                            {
                                if !points.contains(&intersection)
                                    && !overlaps.iter().any(|o| o.intersects(&intersection))
                                {
                                    points.push(intersection);
                                    let attributes = json!({"input": r.attributes, "overlay": overlay[j].attributes});
                                    emit((
                                        Geometry::Point(intersection.into()),
                                        attributes,
                                        id(r),
                                        id(&overlay[j]),
                                    ))?;
                                }
                            }
                        }
                    }
                }
            }
            A::MergeLayers => emit((
                g.clone(),
                json!({"input": r.attributes, "overlay": null}),
                id(r),
                vec![],
            ))?,
            A::DistanceMatrix => {
                let k = params["max_targets"].as_u64().ok_or(Error::InvalidBatch)? as usize;
                let mut order: Vec<(f64, usize)> = b
                    .iter()
                    .enumerate()
                    .map(|(j, h)| (Euclidean.distance(g, h), j))
                    .collect();
                order.sort_by(|x, y| {
                    x.0.total_cmp(&y.0)
                        .then(overlay[x.1].id.cmp(&overlay[y.1].id))
                });
                for (distance, j) in order.into_iter().take(k) {
                    let attributes = json!({
                        "input": r.attributes, "overlay": overlay[j].attributes, "distance": decimal(distance)
                    });
                    emit((g.clone(), attributes, id(r), id(&overlay[j])))?;
                }
            }
            A::SplitByAttribute => {
                let field = params["field"].as_str().ok_or(Error::InvalidBatch)?;
                if attribute_text(r.attributes.get(field)).as_deref() == params["value"].as_str() {
                    emit(keep(g.clone()))?;
                }
            }
            A::SymmetricDifference
            | A::Dbscan
            | A::Kmeans
            | A::Voronoi
            | A::Delaunay
            | A::Hotspot
            | A::KdeHeatmap
            | A::Idw
            | A::Kriging
            | A::TopologyCheck => break,
            _ => return Err(unsupported()),
        }
    }
    match algorithm {
        A::MergeLayers => {
            for (j, h) in b.iter().enumerate() {
                let attributes = json!({"input": null, "overlay": overlay[j].attributes});
                emit((h.clone(), attributes, vec![], id(&overlay[j])))?;
            }
        }
        A::SymmetricDifference => {
            let (ua, ub) = (combined(a, &cancel)?, combined(b, &cancel)?);
            for (side, gs, rows_in, other) in [(0, a, input, &ub), (1, b, overlay, &ua)] {
                for (k, g) in gs.iter().enumerate() {
                    if cancel() {
                        return Err(Error::Cancelled);
                    }
                    for part in poly(g)?.difference(other) {
                        let (attributes, ids) = if side == 0 {
                            (
                                json!({"input": rows_in[k].attributes, "overlay": null}),
                                (id(&rows_in[k]), vec![]),
                            )
                        } else {
                            (
                                json!({"input": null, "overlay": rows_in[k].attributes}),
                                (vec![], id(&rows_in[k])),
                            )
                        };
                        emit((Geometry::Polygon(part), attributes, ids.0, ids.1))?;
                    }
                }
            }
        }
        A::Dbscan | A::Kmeans => {
            let points = MultiPoint(a.iter().map(point).collect::<Result<_, _>>()?);
            let labels = if algorithm == A::Dbscan {
                let min_points = params["min_points"].as_u64().ok_or(Error::InvalidBatch)?;
                points.dbscan(number("eps")?, min_points as usize)
            } else {
                // PostGIS refuses k above the point count, so Web lowers it; do the same.
                let k = (params["clusters"].as_u64().ok_or(Error::InvalidBatch)? as usize)
                    .min(points.0.len());
                kmeans(input, &points.0, k)?
            };
            for ((r, g), cluster) in input.iter().zip(a).zip(renumber(input, &labels)) {
                let attributes = json!({"input": r.attributes, "cluster_id": cluster});
                emit((g.clone(), attributes, id(r), vec![]))?;
            }
        }
        A::Voronoi => {
            let sites: Vec<Coord<f64>> = a
                .iter()
                .map(|g| point(g).map(|p| p.0))
                .collect::<Result<_, _>>()?;
            let (Some(env), true) = (
                MultiPoint::from(sites.clone()).bounding_rect(),
                sites.iter().any(|c| *c != sites[0]),
            ) else {
                return Ok(()); // like ST_VoronoiPolygons: fewer than two distinct points, no cells
            };
            let m = number("buffer_percent")? / 100.0 * env.width().max(env.height());
            let (lo, hi) = (
                env.min() - Coord { x: m, y: m },
                env.max() + Coord { x: m, y: m },
            );
            let clip = vec![
                lo,
                Coord { x: hi.x, y: lo.y },
                hi,
                Coord { x: lo.x, y: hi.y },
            ];
            for (i, r) in input.iter().enumerate() {
                if cancel() {
                    return Err(Error::Cancelled);
                }
                let mut ring = voronoi_cell(sites[i], &sites, clip.clone());
                if ring.len() > 1 && ring.first() == ring.last() {
                    ring.pop();
                }
                let cell = Polygon::new(LineString::from(ring), vec![]);
                if cell.unsigned_area() > 0.0 {
                    emit((Geometry::Polygon(cell), r.attributes.clone(), id(r), vec![]))?;
                }
            }
        }
        A::Delaunay => {
            let points = MultiPoint(a.iter().map(point).collect::<Result<_, _>>()?);
            let triangles = points
                .unconstrained_triangulation()
                .map_err(|e| Error::Spatial(e.to_string()))?;
            // Coincident points share a vertex; it belongs to the smallest feature id, as on Web.
            let owner = |c: Coord<f64>| {
                input
                    .iter()
                    .zip(&points.0)
                    .filter(|(_, p)| p.0 == c)
                    .map(|(r, _)| r.id.as_str())
                    .min()
            };
            for t in triangles {
                let mut ids = t
                    .to_array()
                    .into_iter()
                    .map(owner)
                    .collect::<Option<Vec<_>>>()
                    .ok_or(Error::InvalidBatch)?;
                ids.sort_unstable();
                let attributes = json!({"point_a": ids[0], "point_b": ids[1], "point_c": ids[2]});
                emit((
                    Geometry::Polygon(t.to_polygon()),
                    attributes,
                    ids.iter().map(|s| (*s).to_owned()).collect(),
                    vec![],
                ))?;
            }
        }
        A::Hotspot | A::KdeHeatmap | A::Idw | A::Kriging => {
            for row in sample_rows(algorithm, epsg, params, input, a)? {
                emit(row)?;
            }
        }
        A::TopologyCheck => {
            let ids: Vec<&str> = input.iter().map(|r| r.id.as_str()).collect();
            for issue in crate::topology::check(&ids, a, cancel)? {
                let (attributes, source) = issue.feature.map_or((Value::Null, vec![]), |i| {
                    (input[i].attributes.clone(), id(&input[i]))
                });
                let attributes = json!({
                    "input": attributes, "error_type": issue.kind,
                    "other_feature_id": issue.other.map(|j| &input[j].id), "area": issue.area.map(decimal)
                });
                emit((Geometry::Point(issue.location), attributes, source, vec![]))?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaikin_line_matches_postgis_documentation() {
        // ST_ChaikinSmoothing('LINESTRING (10 140,80 130,100 190,190 150,140 20,120 120,50 30,30 100)', 1)
        let l = LineString::from(vec![
            (10., 140.),
            (80., 130.),
            (100., 190.),
            (190., 150.),
            (140., 20.),
            (120., 120.),
            (50., 30.),
            (30., 100.),
        ]);
        let want = LineString::from(vec![
            (10., 140.),
            (62.5, 132.5),
            (85., 145.),
            (95., 175.),
            (122.5, 180.),
            (167.5, 160.),
            (177.5, 117.5),
            (152.5, 52.5),
            (135., 45.),
            (125., 95.),
            (102.5, 97.5),
            (67.5, 52.5),
            (45., 47.5),
            (30., 100.),
        ]);
        assert_eq!(chaikin_line(l, 1), want);
    }

    #[test]
    fn stops_at_the_first_refused_row() {
        let input: Vec<Input> = ["a", "b"]
            .iter()
            .map(|id| Input {
                id: (*id).into(),
                wkb: vec![],
                attributes: json!({}),
            })
            .collect();
        // 2 x 3001 points if it ran to the end; the caller's limit refuses the first one.
        let a = vec![Geometry::LineString(LineString::from(vec![(0., 0.), (3000., 0.)])); 2];
        let mut calls = 0;
        let result = run(
            AlgorithmId::PointsAlongLines,
            3857,
            &json!({"distance": 1.0}),
            &input,
            &a,
            &[],
            &[],
            &|| false,
            &mut |_| {
                calls += 1;
                Err(Error::Limit)
            },
        );
        assert!(matches!(result, Err(Error::Limit)));
        assert_eq!(calls, 1);
    }

    #[test]
    fn clusters_are_numbered_by_smallest_feature_id() {
        let input: Vec<Input> = ["z", "b", "a", "y"]
            .iter()
            .map(|id| Input {
                id: (*id).into(),
                wkb: vec![],
                attributes: json!({}),
            })
            .collect();
        assert_eq!(
            renumber(&input, &[Some(0), Some(1), Some(0), None]),
            [Some(1), Some(2), Some(1), None]
        );
    }
}
