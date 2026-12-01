use axum::extract::Query;
use axum::http::header::CACHE_CONTROL;
use axum::response::IntoResponse;
use axum::{routing::get, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::LazyLock;
use tokio::sync::Semaphore;

use super::{endpoint, invalid, point, request, unavailable, ApiError, AppState};
use crate::identity::HumanSession;

const MAX_LOCATIONS: usize = 10;
const CRS: &str = "EPSG:4326";
const SOURCE: &str = "OpenStreetMap / Valhalla";
const ATTRIBUTION: &str = "© OpenStreetMap contributors";
static ANALYSES: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/routing/matrix", get(matrix))
        .route("/routing/isochrone", get(isochrone))
        .route("/routing/optimize", get(optimize))
}

pub(super) fn profile(value: Option<&str>) -> Result<&str, ApiError> {
    let value = value.unwrap_or("auto");
    if !matches!(
        value,
        "auto" | "motorcycle" | "motor_scooter" | "pedestrian" | "bicycle" | "truck"
    ) {
        return Err(invalid("Unsupported routing profile."));
    }
    Ok(value)
}

fn locations(input: &str, count: std::ops::RangeInclusive<usize>) -> Result<Vec<Value>, ApiError> {
    if input.len() > 512 {
        return Err(invalid("Location list is too long."));
    }
    let parse = |pair: &str| {
        let (lon, lat) = pair.split_once(',')?;
        let (lon, lat) = (lon.trim().parse().ok()?, lat.trim().parse().ok()?);
        point(lon, lat).then(|| json!({"lon":lon,"lat":lat}))
    };
    let locations = input
        .split(';')
        .map(parse)
        .collect::<Option<Vec<_>>>()
        .filter(|locations| count.contains(&locations.len()))
        .ok_or_else(|| invalid("Invalid location count or longitude,latitude coordinates."))?;
    Ok(locations)
}

async fn valhalla(path: &str, body: Value) -> Result<Value, ApiError> {
    let mut url = endpoint("OVG_VALHALLA_URL", path)?;
    url.query_pairs_mut().append_pair("json", &body.to_string());
    let _permit = ANALYSES
        .try_acquire()
        .map_err(|_| ApiError::from(ovg_core::AppError::rate_limited(Some(1))))?;
    request(url).await
}

fn response(mut body: Value) -> impl IntoResponse {
    body["crs"] = json!(CRS);
    body["source"] = json!(SOURCE);
    body["attribution"] = json!(ATTRIBUTION);
    ([(CACHE_CONTROL, "no-store")], Json(body))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MatrixQuery {
    sources: String,
    targets: String,
    profile: Option<String>,
}

async fn matrix(
    _auth: HumanSession,
    Query(q): Query<MatrixQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let sources = locations(&q.sources, 1..=MAX_LOCATIONS)?;
    let targets = locations(&q.targets, 1..=MAX_LOCATIONS)?;
    let costing = profile(q.profile.as_deref())?;
    let body = valhalla(
        "/sources_to_targets",
        json!({"sources":sources,"targets":targets,"costing":costing,"units":"kilometers","verbose":false}),
    )
    .await?;
    Ok(response(matrix_result(body, sources.len(), targets.len())?))
}

fn valid_table(table: &Value, rows: usize, columns: usize) -> bool {
    table.as_array().is_some_and(|items| {
        items.len() == rows
            && items.iter().all(|row| {
                row.as_array().is_some_and(|cells| {
                    cells.len() == columns
                        && cells.iter().all(|cell| {
                            cell.is_null() || cell.as_f64().is_some_and(|number| number >= 0.0)
                        })
                })
            })
    })
}

fn matrix_result(mut result: Value, rows: usize, columns: usize) -> Result<Value, ApiError> {
    if result["units"] != "kilometers" {
        return Err(unavailable());
    }
    let table = result
        .get_mut("sources_to_targets")
        .ok_or_else(unavailable)?;
    let durations = &table["durations"];
    let distances = &table["distances"];
    if !valid_table(durations, rows, columns)
        || !valid_table(distances, rows, columns)
        || !durations.as_array().zip(distances.as_array()).is_some_and(
            |(time_rows, distance_rows)| {
                time_rows
                    .iter()
                    .zip(distance_rows)
                    .all(|(time_row, distance_row)| {
                        time_row
                            .as_array()
                            .zip(distance_row.as_array())
                            .is_some_and(|(times, distances)| {
                                times
                                    .iter()
                                    .zip(distances)
                                    .all(|(time, distance)| time.is_null() == distance.is_null())
                            })
                    })
            },
        )
    {
        return Err(unavailable());
    }
    Ok(json!({
        "durations_s":table["durations"].take(),
        "distances_km":table["distances"].take(),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IsochroneQuery {
    lon: f64,
    lat: f64,
    minutes: String,
    profile: Option<String>,
}

fn contours(raw: &str) -> Result<Vec<u8>, ApiError> {
    let invalid_contours = || invalid("Use one to four distinct contours from 1 to 60 minutes.");
    if raw.len() > 24 {
        return Err(invalid_contours());
    }
    let mut values = raw
        .split(',')
        .map(|value| value.trim().parse::<u8>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid_contours())?;
    let size = values.len();
    values.sort_unstable();
    values.dedup();
    if !(1..=4).contains(&size)
        || values.len() != size
        || values.iter().any(|value| !(1..=60).contains(value))
    {
        return Err(invalid_contours());
    }
    Ok(values)
}

async fn isochrone(
    _auth: HumanSession,
    Query(q): Query<IsochroneQuery>,
) -> Result<impl IntoResponse, ApiError> {
    if !point(q.lon, q.lat) {
        return Err(invalid("Invalid isochrone origin."));
    }
    let minutes = contours(&q.minutes)?;
    let costing = profile(q.profile.as_deref())?;
    let intervals: Vec<_> = minutes
        .iter()
        .map(|minute| json!({"time":minute}))
        .collect();
    let body = valhalla(
        "/isochrone",
        json!({"locations":[{"lon":q.lon,"lat":q.lat}],"costing":costing,"contours":intervals,"polygons":true}),
    )
    .await?;
    Ok(response(isochrone_result(body, &minutes)?))
}

fn ring_valid(ring: &Value) -> bool {
    ring.as_array().is_some_and(|ring| {
        ring.len() >= 4
            && ring.first() == ring.last()
            && ring.iter().all(|coordinate| {
                matches!(coordinate.as_array().map(Vec::as_slice), Some([lon, lat])
                    if lon.as_f64().zip(lat.as_f64()).is_some_and(|(lon, lat)| point(lon, lat)))
            })
    })
}

fn polygon_valid(polygon: &Value) -> bool {
    polygon
        .as_array()
        .is_some_and(|rings| !rings.is_empty() && rings.iter().all(ring_valid))
}

fn isochrone_result(mut result: Value, minutes: &[u8]) -> Result<Value, ApiError> {
    if result["type"] != "FeatureCollection" {
        return Err(unavailable());
    }
    let features = result["features"].as_array_mut().ok_or_else(unavailable)?;
    if features.len() > 128 {
        return Err(unavailable());
    }
    for feature in features.iter_mut() {
        let props = &feature["properties"];
        let minute = props["contour"]
            .as_f64()
            .filter(|value| minutes.iter().any(|&minute| f64::from(minute) == *value));
        let geometry = &feature["geometry"];
        let coordinates = &geometry["coordinates"];
        let valid = match geometry["type"].as_str() {
            Some("Polygon") => polygon_valid(coordinates),
            Some("MultiPolygon") => coordinates
                .as_array()
                .is_some_and(|polygons| !polygons.is_empty() && polygons.iter().all(polygon_valid)),
            _ => false,
        };
        if !valid || feature["type"] != "Feature" || props["metric"] != "time" {
            return Err(unavailable());
        }
        let minute = minute.ok_or_else(unavailable)?;
        *feature = json!({
            "type":"Feature","properties":{"minutes":minute},"geometry":feature["geometry"].take()
        });
    }
    features.sort_by(|a, b| {
        let minute = |entry: &Value| entry["properties"]["minutes"].as_f64().unwrap_or_default();
        minute(b).total_cmp(&minute(a))
    });
    Ok(json!({"areas":{"type":"FeatureCollection","features":features}}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptimizeQuery {
    locations: String,
    profile: Option<String>,
}

async fn optimize(
    _auth: HumanSession,
    Query(q): Query<OptimizeQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let locations = locations(&q.locations, 3..=MAX_LOCATIONS)?;
    let costing = profile(q.profile.as_deref())?;
    let body = valhalla(
        "/optimized_route",
        json!({"locations":locations,"costing":costing,"units":"kilometers","language":"en-US","shape_format":"polyline6"}),
    )
    .await?;
    Ok(response(optimized_result(body, locations.len())?))
}

fn optimized_result(mut body: Value, count: usize) -> Result<Value, ApiError> {
    let trip = &body["trip"];
    let order = trip["locations"]
        .as_array()
        .and_then(|locations| {
            locations
                .iter()
                .map(|location| location["original_index"].as_u64())
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(unavailable)?;
    let mut sorted = order.clone();
    sorted.sort_unstable();
    if order.first() != Some(&0)
        || order.last() != Some(&(count as u64 - 1))
        || sorted.into_iter().ne(0..count as u64)
        || trip["units"] != "kilometers"
        || ["time", "length"].into_iter().any(|key| {
            !trip["summary"][key]
                .as_f64()
                .is_some_and(|value| value >= 0.0)
        })
        || !trip["legs"].as_array().is_some_and(|legs| {
            legs.len() == count - 1
                && legs
                    .iter()
                    .all(|leg| leg["shape"].as_str().is_some_and(|shape| !shape.is_empty()))
        })
    {
        return Err(unavailable());
    }
    Ok(json!({
        "visit_order":order,"route":{"trip":body["trip"].take()},
        "shape_format":"polyline6","alternatives_supported":false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_bounded_locations_and_time_contours() {
        assert_eq!(
            locations("106.7,10.8;105.8,21.0", 2..=10).unwrap(),
            [
                json!({"lon":106.7,"lat":10.8}),
                json!({"lon":105.8,"lat":21.0})
            ]
        );
        assert!(locations("106.7,10.8;", 1..=10).is_err());
        assert!(locations("10.8,106.7", 1..=10).is_err());
        assert!(locations("nan,10.8", 1..=10).is_err());
        assert!(locations(&["106,11"; 11].join(";"), 1..=10).is_err());
        assert_eq!(contours("20, 5").unwrap(), [5, 20]);
        for value in ["", "0", "10,10", "80", "1,2,3,4,5"] {
            assert!(contours(value).is_err(), "{value}");
        }
    }

    #[test]
    fn preserves_matrix_order_zero_and_unreachable_cells() {
        let matrix = json!({"units":"kilometers","sources_to_targets":{
            "durations":[[0,90,null],[105,12,30]],"distances":[[0,0.4,null],[0.6,0.01,0.1]],
            "unexpected":["provider-only"]
        }});
        assert_eq!(
            matrix_result(matrix.clone(), 2, 3).unwrap(),
            json!({
                "durations_s":[[0,90,null],[105,12,30]],"distances_km":[[0,0.4,null],[0.6,0.01,0.1]]
            })
        );
        assert!(matrix_result(matrix.clone(), 3, 2).is_err());
        let mut miles = matrix;
        miles["units"] = json!("miles");
        assert!(matrix_result(miles, 2, 3).is_err());
        assert!(matrix_result(json!([]), 2, 3).is_err());
        assert!(matrix_result(
            json!({"units":"kilometers","sources_to_targets":{
                "durations":[[null,25],[30,0]],"distances":[[0.5,0.2],[0.4,0]]
            }}),
            2,
            2,
        )
        .is_err());
    }

    #[test]
    fn returns_closed_geojson_polygons_with_requested_intervals() {
        let ring = json!([[106.6, 10.7], [106.7, 10.7], [106.7, 10.8], [106.6, 10.7]]);
        let contours = json!({"type":"FeatureCollection","features":[
            {"type":"Feature","geometry":{"type":"MultiPolygon","coordinates":[[ring]]},
             "properties":{"metric":"time","contour":5.0,"color":"#abcdef"}},
            {"type":"Feature","geometry":{"type":"Polygon","coordinates":[ring]},
             "properties":{"metric":"time","contour":20.0}}
        ]});
        let body = isochrone_result(contours.clone(), &[5, 20]).unwrap();
        assert_eq!(
            body["areas"]["features"][0]["properties"],
            json!({"minutes":20.0})
        );
        assert_eq!(
            body["areas"]["features"][1]["properties"],
            json!({"minutes":5.0})
        );
        assert_eq!(
            body["areas"]["features"][1]["geometry"]["coordinates"][0][0],
            json!(ring)
        );
        assert!(isochrone_result(contours.clone(), &[20]).is_err());
        let mut open = contours;
        open["features"][1]["geometry"]["coordinates"][0][3] = json!([106.6, 10.8]);
        assert!(isochrone_result(open, &[5, 20]).is_err());
    }

    #[test]
    fn verifies_optimized_route_permutation_and_fixed_endpoints() {
        let trip = json!({"units":"kilometers","summary":{"length":1.5,"time":25},
            "locations":[{"original_index":0},{"original_index":2},{"original_index":1},{"original_index":3}],
            "legs":[{"shape":"??_ibE_ibE"},{"shape":"??_ibE_ibE"},{"shape":"??_ibE_ibE"}]
        });
        let request = json!({"trip":trip});
        let body = optimized_result(request.clone(), 4).unwrap();
        assert_eq!(body["visit_order"], json!([0, 2, 1, 3]));
        assert_eq!(body["route"]["trip"], trip);
        let mut swapped_endpoint = request.clone();
        swapped_endpoint["trip"]["locations"][0]["original_index"] = json!(3);
        swapped_endpoint["trip"]["locations"][3]["original_index"] = json!(0);
        assert!(optimized_result(swapped_endpoint, 4).is_err());
        let mut duplicate = request;
        duplicate["trip"]["locations"][2]["original_index"] = json!(2);
        assert!(optimized_result(duplicate, 4).is_err());
    }
}
