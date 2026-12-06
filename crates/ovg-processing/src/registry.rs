//! Metadata and parameter normalization for the R008 processing algorithms.
//!
//! The job service must separately authorize the project and input layers.

use ovg_core::AppError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

const MIN_DISTANCE_METERS: f64 = 0.1;
const MAX_DISTANCE_METERS: f64 = 500_000.0;
const MIN_QUAD_SEGS: i64 = 2;
const MAX_QUAD_SEGS: i64 = 16;
const DEFAULT_QUAD_SEGS: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlgorithmId {
    Buffer,
    Clip,
    Dissolve,
    Difference,
    Intersection,
    Union,
    Reproject,
    SpatialJoin,
    SymmetricDifference,
    MergeLayers,
    Centroids,
    ConvexHull,
    Simplify,
    Smooth,
    Densify,
    LineIntersections,
    CountPointsInPolygon,
    NearestNeighbour,
    PointsAlongLines,
    LocatePointsOnLines,
    Dbscan,
    Kmeans,
    Voronoi,
    Delaunay,
    DistanceMatrix,
    Hotspot,
    KdeHeatmap,
    Idw,
    Kriging,
    SplitByAttribute,
    TopologyCheck,
}

const ANY: &[&str] = &["Point", "LineString", "Polygon"];
const SHAPES: &[&str] = &["LineString", "Polygon"];

impl AlgorithmId {
    /// Whether the job takes a second layer as `overlay_layer_id`.
    #[must_use]
    pub const fn requires_overlay(self) -> bool {
        self.families().1.is_some()
    }

    /// Accepted input and overlay families; an empty overlay list means "same as input".
    const fn families(self) -> (&'static [&'static str], Option<&'static [&'static str]>) {
        match self {
            Self::Buffer
            | Self::Dissolve
            | Self::Reproject
            | Self::Centroids
            | Self::Hotspot
            | Self::SplitByAttribute
            | Self::TopologyCheck => (ANY, None),
            Self::Clip | Self::Difference | Self::Intersection => (ANY, Some(&["Polygon"])),
            Self::Union | Self::SymmetricDifference => (&["Polygon"], Some(&["Polygon"])),
            Self::SpatialJoin | Self::NearestNeighbour => (ANY, Some(ANY)),
            Self::MergeLayers => (ANY, Some(&[])),
            Self::ConvexHull | Self::Simplify | Self::Smooth | Self::Densify => (SHAPES, None),
            Self::LineIntersections => (&["LineString"], Some(&["LineString"])),
            Self::CountPointsInPolygon => (&["Polygon"], Some(&["Point"])),
            Self::PointsAlongLines => (&["LineString"], None),
            Self::LocatePointsOnLines => (&["Point"], Some(&["LineString"])),
            Self::Dbscan
            | Self::Kmeans
            | Self::Voronoi
            | Self::Delaunay
            | Self::KdeHeatmap
            | Self::Idw
            | Self::Kriging => (&["Point"], None),
            Self::DistanceMatrix => (&["Point"], Some(&["Point"])),
        }
    }

    /// Boundary check on single-part families (`Point`, `LineString`, `Polygon`) for both hosts.
    #[must_use]
    pub fn accepts_families(self, input: &str, overlay: Option<&str>) -> bool {
        let (inputs, overlays) = self.families();
        inputs.contains(&input)
            && match (overlays, overlay) {
                (None, None) => true,
                (Some([]), Some(family)) => family == input,
                (Some(allowed), Some(family)) => allowed.contains(&family),
                _ => false,
            }
    }

    /// Unary shape tools keep source feature ids and attributes (1:1, single part in and out).
    #[must_use]
    pub const fn keeps_source(self) -> bool {
        matches!(
            self,
            Self::Centroids
                | Self::ConvexHull
                | Self::Simplify
                | Self::Smooth
                | Self::Densify
                | Self::Voronoi
                | Self::SplitByAttribute
        )
    }

    /// Tools whose rows stand for one input feature publish its fields with an `input_` prefix;
    /// triangles and grid cells aggregate several features and do not.
    #[must_use]
    pub const fn publishes_input_fields(self) -> bool {
        !matches!(
            self,
            Self::Delaunay | Self::KdeHeatmap | Self::Idw | Self::Kriging
        )
    }

    /// Output family; `None` keeps the input family.
    #[must_use]
    pub const fn output_family(self) -> Option<&'static str> {
        match self {
            Self::Buffer
            | Self::Union
            | Self::SymmetricDifference
            | Self::ConvexHull
            | Self::Voronoi
            | Self::Delaunay
            | Self::KdeHeatmap
            | Self::Idw
            | Self::Kriging => Some("Polygon"),
            Self::Centroids
            | Self::LineIntersections
            | Self::PointsAlongLines
            | Self::LocatePointsOnLines
            | Self::TopologyCheck => Some("Point"),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct AlgorithmDescriptor {
    pub id: AlgorithmId,
    pub provider_id: &'static str,
    pub provider_name: &'static str,
    pub category: &'static str,
    pub capabilities: &'static [&'static str],
    pub name: &'static str,
    pub description: &'static str,
    pub required_inputs: &'static [&'static str],
    pub parameters_schema: Value,
}

fn analysis(
    id: AlgorithmId,
    capabilities: &'static [&'static str],
    name: &'static str,
    description: &'static str,
    parameters_schema: Value,
) -> AlgorithmDescriptor {
    AlgorithmDescriptor {
        id,
        provider_id: "openvietgis",
        provider_name: "OpenVietGIS Core",
        category: "vector",
        capabilities,
        name,
        description,
        required_inputs: if id.requires_overlay() {
            &["input_layer_id", "overlay_layer_id"]
        } else {
            &["input_layer_id"]
        },
        parameters_schema,
    }
}

const CRS_LENGTH: f64 = 1_000_000.0;

/// Descriptors in the order returned by the existing processing catalog; SPEC 089 tools follow.
#[must_use]
pub fn algorithm_registry() -> Vec<AlgorithmDescriptor> {
    vec![
        AlgorithmDescriptor {
            id: AlgorithmId::Buffer,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.buffer"],
            name: "Buffer",
            description: "Creates projected-distance buffers (Web Mercator for geographic inputs) and publishes a new Polygon layer.",
            required_inputs: &["input_layer_id"],
            parameters_schema: json!({
                "distance_meters": {
                    "type": "number",
                    "min": MIN_DISTANCE_METERS,
                    "max": MAX_DISTANCE_METERS
                },
                "quad_segs": {
                    "type": "integer",
                    "min": MIN_QUAD_SEGS,
                    "max": MAX_QUAD_SEGS,
                    "default": DEFAULT_QUAD_SEGS
                }
            }),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::Clip,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.clip", "vector.overlay"],
            name: "Clip",
            description: "Clips input layer features to an authorized overlay polygon layer.",
            required_inputs: &["input_layer_id", "overlay_layer_id"],
            parameters_schema: json!({}),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::Dissolve,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.dissolve"],
            name: "Dissolve",
            description: "Unions features globally or grouped by an attribute field into a new layer.",
            required_inputs: &["input_layer_id"],
            parameters_schema: json!({
                "group_by_field": {"type": "string", "nullable": true}
            }),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::Difference,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.difference", "vector.overlay"],
            name: "Difference",
            description: "Subtracts the union of polygon overlay geometries; output includes source feature lineage.",
            required_inputs: &["input_layer_id", "overlay_layer_id"],
            parameters_schema: json!({}),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::Intersection,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.intersection", "vector.overlay"],
            name: "Intersection",
            description: "Intersects each input feature with each overlapping polygon; output includes both feature IDs, not a full attribute join.",
            required_inputs: &["input_layer_id", "overlay_layer_id"],
            parameters_schema: json!({}),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::Union,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.union", "vector.overlay"],
            name: "Union",
            description: "Polygon overlay union with both input schemas, including unmatched parts.",
            required_inputs: &["input_layer_id", "overlay_layer_id"],
            parameters_schema: json!({}),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::Reproject,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.reproject"],
            name: "Reproject",
            description: "Transforms geometries using approved directed CRS pipelines or bounded native VN-2000 projections. Datum changes require trusted regional evidence. Retains attributes.",
            required_inputs: &["input_layer_id"],
            parameters_schema: json!({"target_srid":{"type":"integer","enum":[4326,3857,4756,3405,3406,5896,5897,5898,5899,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218]}}),
        },
        AlgorithmDescriptor {
            id: AlgorithmId::SpatialJoin,
            provider_id: "openvietgis",
            provider_name: "OpenVietGIS Core",
            category: "vector",
            capabilities: &["vector.read", "geometry.spatial_join", "vector.overlay"],
            name: "Spatial Join",
            description: "Join attributes by a spatial predicate, retaining input geometry with inner or left join and deterministic first or all matches.",
            required_inputs: &["input_layer_id", "overlay_layer_id"],
            parameters_schema: json!({
                "predicate":{"type":"string","enum":["intersects","within","contains","touches","overlaps","crosses","equals"],"default":"intersects"},
                "join_type":{"type":"string","enum":["left","inner"],"default":"left"},
                "match_mode":{"type":"string","enum":["all","first"],"default":"all"}
            }),
        },
        analysis(
            AlgorithmId::SymmetricDifference,
            &["vector.read", "geometry.symmetric_difference", "vector.overlay"],
            "Symmetric Difference",
            "Polygon parts covered by exactly one of the two layers, with both schemas and feature lineage.",
            json!({}),
        ),
        analysis(
            AlgorithmId::MergeLayers,
            &["vector.read", "vector.merge", "vector.overlay"],
            "Merge Vector Layers",
            "Appends two layers of the same geometry family; the second layer is reprojected to the input CRS. Keeps both schemas.",
            json!({}),
        ),
        analysis(
            AlgorithmId::Centroids,
            &["vector.read", "geometry.centroid"],
            "Centroids",
            "One planar centroid point per feature; keeps feature ids and attributes. A concave polygon's centroid can fall outside it.",
            json!({}),
        ),
        analysis(
            AlgorithmId::ConvexHull,
            &["vector.read", "geometry.convex_hull"],
            "Convex Hull",
            "Convex hull polygon of each line or polygon feature; keeps feature ids and attributes and drops collinear hulls.",
            json!({}),
        ),
        analysis(
            AlgorithmId::Simplify,
            &["vector.read", "geometry.simplify"],
            "Simplify",
            "Douglas-Peucker simplification with a tolerance in layer CRS units; a feature whose result would be invalid is kept unchanged.",
            json!({"tolerance": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH}}),
        ),
        analysis(
            AlgorithmId::Smooth,
            &["vector.read", "geometry.smooth"],
            "Smooth",
            "Chaikin corner cutting; line end points are kept. A feature whose result would be invalid is kept unchanged.",
            json!({"iterations": {"type": "integer", "min": 1, "max": 5, "default": 1}}),
        ),
        analysis(
            AlgorithmId::Densify,
            &["vector.read", "geometry.densify"],
            "Densify by Interval",
            "Adds evenly spaced vertices so no segment is longer than the interval in layer CRS units; at most 4096 vertices per feature.",
            json!({"max_segment_length": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH}}),
        ),
        analysis(
            AlgorithmId::LineIntersections,
            &["vector.read", "geometry.line_intersections", "vector.overlay"],
            "Line Intersections",
            "Crossing points of input and overlay lines with both feature ids and schemas; collinear overlaps are not points.",
            json!({}),
        ),
        analysis(
            AlgorithmId::CountPointsInPolygon,
            &["vector.read", "geometry.count_points", "vector.overlay"],
            "Count Points in Polygon",
            "Counts overlay points intersecting each polygon (boundary included) into point_count; keeps the polygon schema.",
            json!({}),
        ),
        analysis(
            AlgorithmId::NearestNeighbour,
            &["vector.read", "geometry.nearest", "vector.overlay"],
            "Join Attributes by Nearest",
            "Joins the nearest overlay feature (ties broken by feature id) with its planar distance in layer CRS units.",
            json!({}),
        ),
        analysis(
            AlgorithmId::PointsAlongLines,
            &["vector.read", "geometry.points_along_lines", "linear_referencing"],
            "Points Along Lines",
            "A point every interval (layer CRS units) from the start of each line, with distance_along; at most 4096 points per line.",
            json!({"distance": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH}}),
        ),
        analysis(
            AlgorithmId::LocatePointsOnLines,
            &["vector.read", "geometry.locate_along", "linear_referencing", "vector.overlay"],
            "Locate Points Along Lines",
            "For each point: the nearest overlay line, the measure along it and the offset distance, in layer CRS units.",
            json!({}),
        ),
        analysis(
            AlgorithmId::Dbscan,
            &["vector.read", "analysis.cluster", "analysis.dbscan"],
            "DBSCAN Clustering",
            "Density clusters of points within eps (layer CRS units); min_points counts the point itself. Noise has no cluster_id.",
            json!({
                "eps": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH},
                "min_points": {"type": "integer", "min": 1, "max": 1000, "default": 5}
            }),
        ),
        analysis(
            AlgorithmId::Kmeans,
            &["vector.read", "analysis.cluster", "analysis.kmeans"],
            "K-means Clustering",
            "Partitions points into at most k clusters by planar distance; cluster ids follow the smallest member feature id.",
            json!({"clusters": {"type": "integer", "min": 1, "max": 100, "default": 5}}),
        ),
        analysis(
            AlgorithmId::Voronoi,
            &["vector.read", "geometry.voronoi"],
            "Voronoi Polygons",
            "One cell per point, clipped to the input extent grown by buffer_percent of its larger side; keeps point ids and attributes.",
            json!({"buffer_percent": {"type": "number", "min": 0, "max": 100, "default": 0}}),
        ),
        analysis(
            AlgorithmId::Delaunay,
            &["vector.read", "geometry.delaunay"],
            "Delaunay Triangulation",
            "Triangles over the points with their vertex feature ids in point_a, point_b and point_c; cocircular points have no unique answer.",
            json!({}),
        ),
        analysis(
            AlgorithmId::DistanceMatrix,
            &["vector.read", "analysis.distance_matrix", "vector.overlay"],
            "Distance Matrix",
            "For each input point, the max_targets nearest overlay points (ties by feature id) with planar distance in layer CRS units.",
            json!({"max_targets": {"type": "integer", "min": 1, "max": 1000, "default": 1000}}),
        ),
        analysis(
            AlgorithmId::Hotspot,
            &["vector.read", "analysis.hotspot"],
            "Hot Spot Analysis (Getis-Ord Gi*)",
            "Gi* z-score (gi_z) and two-sided p-value (gi_p) of a numeric field on feature centroids, with binary distance-band or k-nearest weights.",
            json!({
                "field": {"type": "string", "min": 1, "max": FIELD_ID},
                "weights": {"type": "string", "enum": ["distance_band", "k_nearest"], "default": "distance_band"},
                "distance": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH, "nullable": true},
                "neighbours": {"type": "integer", "min": 1, "max": 100, "default": 8}
            }),
        ),
        analysis(
            AlgorithmId::KdeHeatmap,
            &["vector.read", "analysis.kde"],
            "Heatmap (Kernel Density)",
            "Quartic kernel density on a square grid of polygons (at most 4096 cells); empty cells are omitted.",
            json!({
                "radius": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH},
                "cell_size": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH}
            }),
        ),
        analysis(
            AlgorithmId::Idw,
            &["vector.read", "analysis.interpolation", "analysis.idw"],
            "IDW Interpolation",
            "Inverse distance weighting of a numeric field onto a grid of polygons (at most 4096 cells) over the point extent.",
            json!({
                "field": {"type": "string", "min": 1, "max": FIELD_ID},
                "cell_size": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH},
                "power": {"type": "number", "min": 0.5, "max": 4, "default": 2}
            }),
        ),
        analysis(
            AlgorithmId::Kriging,
            &["vector.read", "analysis.interpolation", "analysis.kriging"],
            "Ordinary Kriging",
            "Ordinary kriging of a numeric field (6 to 256 samples, fitted exponential variogram) onto a grid of polygons with value and model variance.",
            json!({
                "field": {"type": "string", "min": 1, "max": FIELD_ID},
                "cell_size": {"type": "number", "min": 0.000_001, "max": CRS_LENGTH}
            }),
        ),
        analysis(
            AlgorithmId::SplitByAttribute,
            &["vector.read", "vector.split"],
            "Split Vector Layer (one value)",
            "Features whose field equals value, with ids and attributes; run one job per value for a layer per value.",
            json!({
                "field": {"type": "string", "min": 1, "max": FIELD_ID},
                "value": {"type": "string", "max": 4096}
            }),
        ),
        analysis(
            AlgorithmId::TopologyCheck,
            &["vector.read", "topology.check"],
            "Check Topology",
            "Point error layer: invalid geometries, polygon overlaps and gaps inside the layer, and dangling line ends.",
            json!({}),
        ),
    ]
}

/// Longest accepted field id in analysis parameters.
const FIELD_ID: usize = 128;

/// Validate parameters and return the canonical job payload.
pub fn validate_algorithm_parameters(
    algorithm_id: AlgorithmId,
    parameters: &Map<String, Value>,
) -> Result<Value, AppError> {
    match algorithm_id {
        AlgorithmId::Buffer => validate_buffer(parameters),
        AlgorithmId::Clip if parameters.is_empty() => Ok(json!({})),
        AlgorithmId::Clip => Err(AppError::validation(
            "INVALID_PARAMETERS",
            "unknown clip parameter",
        )),
        AlgorithmId::Dissolve => validate_dissolve(parameters),
        AlgorithmId::Difference | AlgorithmId::Intersection | AlgorithmId::Union
            if parameters.is_empty() =>
        {
            Ok(json!({}))
        }
        AlgorithmId::Difference | AlgorithmId::Intersection | AlgorithmId::Union => Err(
            AppError::validation("INVALID_PARAMETERS", "unknown overlay parameter"),
        ),
        AlgorithmId::Reproject => {
            let srid = parameters.get("target_srid").and_then(Value::as_i64);
            if parameters.len() != 1
                || !srid
                    .and_then(|v| u32::try_from(v).ok())
                    .is_some_and(ovg_core::crs::is_processing_crs)
            {
                return Err(AppError::validation("INVALID_PARAMETERS", "target_srid must be an approved web or native VN-2000 CRS; regional evidence is checked at execution"));
            }
            Ok(json!({"target_srid": srid}))
        }
        AlgorithmId::SpatialJoin => {
            if parameters
                .keys()
                .any(|k| !matches!(k.as_str(), "predicate" | "join_type" | "match_mode"))
            {
                return Err(AppError::validation(
                    "INVALID_PARAMETERS",
                    "unknown spatial join parameter",
                ));
            }
            let pick = |key: &str, default: &str, allowed: &[&str]| -> Result<String, AppError> {
                let value = match parameters.get(key) {
                    None => default,
                    Some(v) => v.as_str().ok_or_else(|| {
                        AppError::validation(
                            "INVALID_PARAMETERS",
                            "spatial join parameter must be a string",
                        )
                    })?,
                };
                if !allowed.contains(&value) {
                    return Err(AppError::validation(
                        "INVALID_PARAMETERS",
                        "unsupported spatial join option",
                    ));
                }
                Ok(value.to_owned())
            };
            Ok(json!({
                "predicate":pick("predicate","intersects",&["intersects","within","contains","touches","overlaps","crosses","equals"])?,
                "join_type":pick("join_type","left",&["left","inner"])?,
                "match_mode":pick("match_mode","all",&["all","first"])?
            }))
        }
        _ => {
            let descriptor = algorithm_registry()
                .into_iter()
                .find(|descriptor| descriptor.id == algorithm_id)
                .ok_or_else(|| AppError::validation("INVALID_ALGORITHM", "unknown algorithm"))?;
            let clean = validate_schema(&descriptor.parameters_schema, parameters)?;
            if algorithm_id == AlgorithmId::Hotspot
                && clean["weights"] == "distance_band"
                && clean["distance"].is_null()
            {
                return Err(AppError::validation(
                    "INVALID_PARAMETERS",
                    "distance is required for distance_band weights",
                ));
            }
            Ok(clean)
        }
    }
}

/// Flat registry schema check without coercion: unknown keys, wrong JSON types, values (string
/// lengths) outside `min..=max` or `enum`, and missing values without `default` are rejected.
/// An explicit `null` counts as missing, so a cleared optional field takes its default; a
/// `nullable` rule turns a missing or null value into null.
fn validate_schema(schema: &Value, parameters: &Map<String, Value>) -> Result<Value, AppError> {
    let invalid = |message: String| AppError::validation("INVALID_PARAMETERS", message);
    let rules = schema
        .as_object()
        .ok_or_else(|| invalid("invalid schema".into()))?;
    if let Some(key) = parameters.keys().find(|key| !rules.contains_key(*key)) {
        return Err(invalid(format!("unknown parameter {key}")));
    }
    let mut clean = Map::new();
    for (key, rule) in rules {
        let value = parameters
            .get(key)
            .filter(|value| !value.is_null())
            .or_else(|| rule.get("default"));
        if rule["nullable"] == true && value.is_none_or(Value::is_null) {
            clean.insert(key.clone(), Value::Null);
            continue;
        }
        let Some(value) = value else {
            return Err(invalid(format!("{key} is required")));
        };
        let within = |v: f64| {
            rule.get("min")
                .and_then(Value::as_f64)
                .is_none_or(|min| v >= min)
                && rule
                    .get("max")
                    .and_then(Value::as_f64)
                    .is_none_or(|max| v <= max)
        };
        let normalized = match rule["type"].as_str() {
            Some("number") => value
                .as_f64()
                .filter(|v| v.is_finite() && within(*v))
                .map(Value::from),
            Some("integer") => value
                .as_i64()
                .filter(|v| within(*v as f64))
                .map(Value::from),
            Some("string") => value
                .as_str()
                .filter(|v| {
                    within(v.chars().count() as f64)
                        && rule
                            .get("enum")
                            .and_then(Value::as_array)
                            .is_none_or(|allowed| allowed.iter().any(|a| a == v))
                })
                .map(Value::from),
            _ => None,
        };
        let normalized = normalized.ok_or_else(|| {
            let bounds = match (rule.get("min"), rule.get("max")) {
                (Some(min), Some(max)) => format!(" between {min} and {max}"),
                _ => String::new(),
            };
            let kind = match rule["type"].as_str() {
                Some("integer") => "an integer",
                Some("string") => "a supported string",
                _ => "a number",
            };
            invalid(format!("{key} must be {kind}{bounds}"))
        })?;
        clean.insert(key.clone(), normalized);
    }
    Ok(Value::Object(clean))
}

fn validate_buffer(parameters: &Map<String, Value>) -> Result<Value, AppError> {
    if parameters
        .keys()
        .any(|key| !matches!(key.as_str(), "distance_meters" | "quad_segs"))
    {
        return Err(AppError::validation(
            "INVALID_PARAMETERS",
            "unknown buffer parameter",
        ));
    }

    let distance = parameters
        .get("distance_meters")
        .and_then(Value::as_f64)
        .filter(|value| (MIN_DISTANCE_METERS..=MAX_DISTANCE_METERS).contains(value))
        .ok_or_else(|| {
            AppError::validation(
                "INVALID_PARAMETERS",
                "distance_meters must be a number between 0.1 and 500000",
            )
        })?;

    let quad_segs = match parameters.get("quad_segs") {
        None => DEFAULT_QUAD_SEGS,
        Some(value) => value
            .as_i64()
            .filter(|value| (MIN_QUAD_SEGS..=MAX_QUAD_SEGS).contains(value))
            .ok_or_else(|| {
                AppError::validation("INVALID_PARAMETERS", "quad_segs must be between 2 and 16")
            })?,
    };

    Ok(json!({ "distance_meters": distance, "quad_segs": quad_segs }))
}

fn validate_dissolve(parameters: &Map<String, Value>) -> Result<Value, AppError> {
    if parameters.keys().any(|key| key != "group_by_field") {
        return Err(AppError::validation(
            "INVALID_PARAMETERS",
            "unknown dissolve parameter",
        ));
    }

    let group_field = match parameters.get("group_by_field") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => {
            // Python str.strip also treats these ASCII separators as whitespace.
            let trimmed = value.trim_matches(|character: char| {
                character.is_whitespace() || matches!(character, '\u{001c}'..='\u{001f}')
            });
            Some(trimmed).filter(|field| !field.is_empty())
        }
        Some(_) => {
            return Err(AppError::validation(
                "INVALID_PARAMETERS",
                "group_by_field must be a field id string or null",
            ));
        }
    };

    Ok(json!({ "group_by_field": group_field }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(algorithm: AlgorithmId, parameters: Value) -> Result<Value, AppError> {
        validate_algorithm_parameters(algorithm, parameters.as_object().unwrap())
    }

    #[test]
    fn matches_the_legacy_catalog_wire_shape_and_order() {
        assert_eq!(
            json!({ "items": &algorithm_registry()[..3] }),
            json!({
                "items": [
                    {
                        "id": "buffer",
                        "provider_id": "openvietgis",
                        "provider_name": "OpenVietGIS Core",
                        "category": "vector",
                        "capabilities": ["vector.read", "geometry.buffer"],
                        "name": "Buffer",
                        "description": "Creates projected-distance buffers (Web Mercator for geographic inputs) and publishes a new Polygon layer.",
                        "required_inputs": ["input_layer_id"],
                        "parameters_schema": {
                            "distance_meters": {"type": "number", "min": 0.1, "max": 500_000.0},
                            "quad_segs": {"type": "integer", "min": 2, "max": 16, "default": 8}
                        }
                    },
                    {
                        "id": "clip",
                        "provider_id": "openvietgis",
                        "provider_name": "OpenVietGIS Core",
                        "category": "vector",
                        "capabilities": ["vector.read", "geometry.clip", "vector.overlay"],
                        "name": "Clip",
                        "description": "Clips input layer features to an authorized overlay polygon layer.",
                        "required_inputs": ["input_layer_id", "overlay_layer_id"],
                        "parameters_schema": {}
                    },
                    {
                        "id": "dissolve",
                        "provider_id": "openvietgis",
                        "provider_name": "OpenVietGIS Core",
                        "category": "vector",
                        "capabilities": ["vector.read", "geometry.dissolve"],
                        "name": "Dissolve",
                        "description": "Unions features globally or grouped by an attribute field into a new layer.",
                        "required_inputs": ["input_layer_id"],
                        "parameters_schema": {
                            "group_by_field": {"type": "string", "nullable": true}
                        }
                    }
                ]
            })
        );
        assert_eq!(
            serde_json::from_value::<AlgorithmId>(json!("clip")).unwrap(),
            AlgorithmId::Clip
        );
        assert!(serde_json::from_value::<AlgorithmId>(json!("Clip")).is_err());
    }

    #[test]
    fn expanded_overlay_catalog() {
        let catalog = algorithm_registry();
        assert_eq!(catalog[3].id, AlgorithmId::Difference);
        assert_eq!(catalog[4].id, AlgorithmId::Intersection);
        for algorithm in [AlgorithmId::Difference, AlgorithmId::Intersection] {
            assert_eq!(validate(algorithm, json!({})).unwrap(), json!({}));
            assert!(validate(algorithm, json!({"unexpected": 1})).is_err());
        }
    }

    #[test]
    fn validates_new_vector_algorithms() {
        assert_eq!(
            algorithm_registry()[..8]
                .iter()
                .map(|d| d.id)
                .collect::<Vec<_>>(),
            [
                AlgorithmId::Buffer,
                AlgorithmId::Clip,
                AlgorithmId::Dissolve,
                AlgorithmId::Difference,
                AlgorithmId::Intersection,
                AlgorithmId::Union,
                AlgorithmId::Reproject,
                AlgorithmId::SpatialJoin
            ]
        );
        assert_eq!(validate(AlgorithmId::Union, json!({})).unwrap(), json!({}));
        assert_eq!(
            validate(AlgorithmId::Reproject, json!({"target_srid":3857})).unwrap(),
            json!({"target_srid":3857})
        );
        assert!(validate(AlgorithmId::Reproject, json!({"target_srid":"3857"})).is_err());
        assert!(validate(AlgorithmId::Reproject, json!({"target_srid":3405})).is_ok());
        assert!(validate(AlgorithmId::Reproject, json!({"target_srid":9999})).is_err());
        assert_eq!(
            validate(AlgorithmId::Reproject, json!({"target_srid":5899})).unwrap(),
            json!({"target_srid":5899})
        );
        assert_eq!(
            validate(AlgorithmId::SpatialJoin, json!({})).unwrap(),
            json!({"predicate":"intersects","join_type":"left","match_mode":"all"})
        );
        assert!(validate(AlgorithmId::SpatialJoin, json!({"predicate":"ST_Anything"})).is_err());
        assert!(validate(AlgorithmId::SpatialJoin, json!({"match_mode":"random"})).is_err());
    }

    #[test]
    fn normalizes_buffer_distance_and_optional_segment_count() {
        let distances = [json!(0.1), json!(12.5), json!(250), json!(500_000)];
        for distance in distances {
            let normalized = distance.as_f64().unwrap();
            assert_eq!(
                validate(AlgorithmId::Buffer, json!({"distance_meters": distance})).unwrap(),
                json!({"distance_meters": normalized, "quad_segs": 8})
            );
        }
        assert_eq!(
            validate(
                AlgorithmId::Buffer,
                json!({"distance_meters": 0.1, "quad_segs": 2})
            )
            .unwrap(),
            json!({"distance_meters": 0.1, "quad_segs": 2})
        );
        assert_eq!(
            validate(
                AlgorithmId::Buffer,
                json!({"distance_meters": 500_000, "quad_segs": 16})
            )
            .unwrap(),
            json!({"distance_meters": 500_000.0, "quad_segs": 16})
        );
    }

    #[test]
    fn rejects_buffer_parameters_without_coercion() {
        let cases = [
            (json!({"unexpected": 1}), "unknown buffer parameter"),
            (
                json!({}),
                "distance_meters must be a number between 0.1 and 500000",
            ),
            (
                json!({"distance_meters": true}),
                "distance_meters must be a number between 0.1 and 500000",
            ),
            (
                json!({"distance_meters": "1000"}),
                "distance_meters must be a number between 0.1 and 500000",
            ),
            (
                json!({"distance_meters": 0.09}),
                "distance_meters must be a number between 0.1 and 500000",
            ),
            (
                json!({"distance_meters": 500_001}),
                "distance_meters must be a number between 0.1 and 500000",
            ),
            (
                json!({"distance_meters": 100, "quad_segs": 2.0}),
                "quad_segs must be between 2 and 16",
            ),
            (
                json!({"distance_meters": 100, "quad_segs": "8"}),
                "quad_segs must be between 2 and 16",
            ),
            (
                json!({"distance_meters": 100, "quad_segs": null}),
                "quad_segs must be between 2 and 16",
            ),
            (
                json!({"distance_meters": 100, "quad_segs": 1}),
                "quad_segs must be between 2 and 16",
            ),
            (
                json!({"distance_meters": 100, "quad_segs": 17}),
                "quad_segs must be between 2 and 16",
            ),
        ];

        for (parameters, message) in cases {
            let error = validate(AlgorithmId::Buffer, parameters).unwrap_err();
            assert_eq!(error.code(), "INVALID_PARAMETERS");
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn validates_clip_and_normalizes_optional_dissolve_grouping() {
        assert_eq!(validate(AlgorithmId::Clip, json!({})).unwrap(), json!({}));
        let dissolve_cases = [
            (json!({}), Value::Null),
            (json!({"group_by_field": null}), Value::Null),
            (json!({"group_by_field": " \t  "}), Value::Null),
            (
                json!({"group_by_field": "\u{001c} Quận \u{00a0}"}),
                json!("Quận"),
            ),
        ];
        for (parameters, group_field) in dissolve_cases {
            assert_eq!(
                validate(AlgorithmId::Dissolve, parameters).unwrap(),
                json!({"group_by_field": group_field})
            );
        }

        let invalid_cases = [
            (
                AlgorithmId::Clip,
                json!({"unexpected": 1}),
                "unknown clip parameter",
            ),
            (
                AlgorithmId::Dissolve,
                json!({"unexpected": 1}),
                "unknown dissolve parameter",
            ),
            (
                AlgorithmId::Dissolve,
                json!({"group_by_field": 1}),
                "group_by_field must be a field id string or null",
            ),
        ];
        for (algorithm, parameters, message) in invalid_cases {
            let error = validate(algorithm, parameters).unwrap_err();
            assert_eq!(error.code(), "INVALID_PARAMETERS");
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn spec089_catalog_is_unique_and_round_trips_ids() {
        let catalog = algorithm_registry();
        assert_eq!(catalog.len(), 31);
        for (i, descriptor) in catalog.iter().enumerate() {
            assert!(catalog[..i].iter().all(|other| other.id != descriptor.id));
            let wire = serde_json::to_value(descriptor).unwrap();
            assert_eq!(
                serde_json::from_value::<AlgorithmId>(wire["id"].clone()).unwrap(),
                descriptor.id
            );
            assert_eq!(
                descriptor.required_inputs.contains(&"overlay_layer_id"),
                descriptor.id.requires_overlay()
            );
            assert!(descriptor.capabilities.contains(&"vector.read"));
        }
        assert_eq!(
            serde_json::to_value(AlgorithmId::CountPointsInPolygon).unwrap(),
            json!("count_points_in_polygon")
        );
    }

    #[test]
    fn spec089_schema_validation_applies_defaults_and_rejects_coercion() {
        assert_eq!(
            validate(AlgorithmId::Centroids, json!({})).unwrap(),
            json!({})
        );
        assert_eq!(
            validate(AlgorithmId::Smooth, json!({})).unwrap(),
            json!({"iterations": 1})
        );
        assert_eq!(
            validate(AlgorithmId::Simplify, json!({"tolerance": 2})).unwrap(),
            json!({"tolerance": 2.0})
        );
        assert_eq!(
            validate(AlgorithmId::Dbscan, json!({"eps": 1.5})).unwrap(),
            json!({"eps": 1.5, "min_points": 5})
        );
        // The Modeler saves a cleared optional field as null; it takes the default.
        assert_eq!(
            validate(AlgorithmId::Dbscan, json!({"eps": 1.5, "min_points": null})).unwrap(),
            json!({"eps": 1.5, "min_points": 5})
        );
        assert_eq!(
            validate(AlgorithmId::Kmeans, json!({"clusters": null})).unwrap(),
            json!({"clusters": 5})
        );
        assert_eq!(
            validate(AlgorithmId::Smooth, json!({"iterations": null})).unwrap(),
            json!({"iterations": 1})
        );
        let cases = [
            (
                AlgorithmId::Centroids,
                json!({"x": 1}),
                "unknown parameter x",
            ),
            (AlgorithmId::Simplify, json!({}), "tolerance is required"),
            (
                AlgorithmId::Simplify,
                json!({"tolerance": "2"}),
                "tolerance must be a number between 1e-6 and 1000000.0",
            ),
            (
                AlgorithmId::Densify,
                json!({"max_segment_length": 0}),
                "max_segment_length must be a number between 1e-6 and 1000000.0",
            ),
            (
                AlgorithmId::Smooth,
                json!({"iterations": 2.0}),
                "iterations must be an integer between 1 and 5",
            ),
            (
                AlgorithmId::Smooth,
                json!({"iterations": 6}),
                "iterations must be an integer between 1 and 5",
            ),
            (
                AlgorithmId::Simplify,
                json!({"tolerance": null}),
                "tolerance is required",
            ),
        ];
        for (algorithm, parameters, message) in cases {
            let error = validate(algorithm, parameters).unwrap_err();
            assert_eq!(error.code(), "INVALID_PARAMETERS");
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn spec089_geometry_families_are_checked_for_both_inputs() {
        use AlgorithmId as A;
        assert!(A::Centroids.accepts_families("Point", None));
        assert!(!A::Centroids.accepts_families("Point", Some("Point")));
        assert!(A::ConvexHull.accepts_families("LineString", None));
        assert!(!A::ConvexHull.accepts_families("Point", None));
        assert!(A::MergeLayers.accepts_families("LineString", Some("LineString")));
        assert!(!A::MergeLayers.accepts_families("LineString", Some("Polygon")));
        assert!(A::CountPointsInPolygon.accepts_families("Polygon", Some("Point")));
        assert!(!A::CountPointsInPolygon.accepts_families("Point", Some("Polygon")));
        assert!(A::LocatePointsOnLines.accepts_families("Point", Some("LineString")));
        assert!(!A::Dbscan.accepts_families("Polygon", None));
        assert!(!A::LineIntersections.accepts_families("LineString", None));
        // Existing algorithms keep their R008 rules.
        assert!(A::Clip.accepts_families("Point", Some("Polygon")));
        assert!(!A::Clip.accepts_families("Point", Some("Point")));
        assert!(A::SpatialJoin.accepts_families("Point", Some("LineString")));
        assert!(!A::Union.accepts_families("LineString", Some("Polygon")));
        assert_eq!(A::Centroids.output_family(), Some("Point"));
        assert_eq!(A::Simplify.output_family(), None);
    }

    #[test]
    fn spec095_families_and_output_families() {
        use AlgorithmId as A;
        for tool in [A::Voronoi, A::Delaunay, A::KdeHeatmap, A::Idw, A::Kriging] {
            assert!(tool.accepts_families("Point", None));
            assert!(!tool.accepts_families("Polygon", None));
            assert_eq!(tool.output_family(), Some("Polygon"));
        }
        assert!(A::DistanceMatrix.accepts_families("Point", Some("Point")));
        assert!(!A::DistanceMatrix.accepts_families("Point", Some("Polygon")));
        assert!(!A::DistanceMatrix.accepts_families("Point", None));
        for tool in [A::Hotspot, A::SplitByAttribute, A::TopologyCheck] {
            assert!(tool.accepts_families("LineString", None));
            assert!(!tool.requires_overlay());
        }
        assert_eq!(A::TopologyCheck.output_family(), Some("Point"));
        assert_eq!(A::SplitByAttribute.output_family(), None);
        assert_eq!(
            serde_json::to_value(A::KdeHeatmap).unwrap(),
            json!("kde_heatmap")
        );
    }

    #[test]
    fn spec095_schema_strings_nullables_and_hotspot_weights() {
        assert_eq!(
            validate(AlgorithmId::Voronoi, json!({})).unwrap(),
            json!({"buffer_percent": 0.0})
        );
        assert_eq!(
            validate(AlgorithmId::DistanceMatrix, json!({})).unwrap(),
            json!({"max_targets": 1000})
        );
        assert_eq!(
            validate(AlgorithmId::Idw, json!({"field": "z", "cell_size": 10})).unwrap(),
            json!({"field": "z", "cell_size": 10.0, "power": 2.0})
        );
        assert_eq!(
            validate(AlgorithmId::Hotspot, json!({"field": "z", "distance": 5})).unwrap(),
            json!({"field": "z", "weights": "distance_band", "distance": 5.0, "neighbours": 8})
        );
        assert_eq!(
            validate(
                AlgorithmId::Hotspot,
                json!({"field": "z", "weights": "k_nearest", "distance": null, "neighbours": 3})
            )
            .unwrap(),
            json!({"field": "z", "weights": "k_nearest", "distance": null, "neighbours": 3})
        );
        assert_eq!(
            validate(
                AlgorithmId::SplitByAttribute,
                json!({"field": "kind", "value": ""})
            )
            .unwrap(),
            json!({"field": "kind", "value": ""})
        );
        let cases = [
            (
                AlgorithmId::Hotspot,
                json!({"field": "z"}),
                "distance is required for distance_band weights",
            ),
            (
                AlgorithmId::Hotspot,
                json!({"field": "z", "distance": 1, "weights": "queen"}),
                "weights must be a supported string",
            ),
            (
                AlgorithmId::Hotspot,
                json!({"field": "", "distance": 1}),
                "field must be a supported string between 1 and 128",
            ),
            (
                AlgorithmId::Idw,
                json!({"field": "z", "cell_size": 1, "power": 5}),
                "power must be a number between 0.5 and 4",
            ),
            (
                AlgorithmId::Kriging,
                json!({"field": 3, "cell_size": 1}),
                "field must be a supported string between 1 and 128",
            ),
            (
                AlgorithmId::SplitByAttribute,
                json!({"field": "kind", "value": 2}),
                "value must be a supported string",
            ),
            (
                AlgorithmId::KdeHeatmap,
                json!({"radius": "5", "cell_size": 1}),
                "radius must be a number between 1e-6 and 1000000.0",
            ),
            (
                AlgorithmId::Voronoi,
                json!({"buffer_percent": 101}),
                "buffer_percent must be a number between 0 and 100",
            ),
            (
                AlgorithmId::DistanceMatrix,
                json!({"max_targets": 0}),
                "max_targets must be an integer between 1 and 1000",
            ),
            (
                AlgorithmId::TopologyCheck,
                json!({"rule": "gap"}),
                "unknown parameter rule",
            ),
        ];
        for (algorithm, parameters, message) in cases {
            let error = validate(algorithm, parameters).unwrap_err();
            assert_eq!(error.code(), "INVALID_PARAMETERS");
            assert_eq!(error.to_string(), message);
        }
        let long = "x".repeat(4097);
        assert!(validate(
            AlgorithmId::SplitByAttribute,
            json!({"field": "k", "value": long})
        )
        .is_err());
    }
}
