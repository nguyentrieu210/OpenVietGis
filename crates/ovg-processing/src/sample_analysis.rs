//! SPEC 095 numeric-sample tools: Getis-Ord Gi* hot spots, quartic KDE heatmap, IDW and ordinary
//! kriging. One implementation for both hosts: Web loads the samples with PostGIS
//! (`ovg_storage::processing_jobs`), Desktop/mobile from `geo` centroids. Coordinates and
//! distances are planar layer-CRS units. IDW and kriging are the E08 preview estimators.
use crate::registry::AlgorithmId;
use ovg_core::crs::{lookup_crs, CrsUnit};
use ovg_core::AppError;
use ovg_spatial::professional_preview::{idw_values, kriging_values, Sample};
use serde_json::{json, Value};

/// Grid cells per job, on both hosts.
pub const MAX_GRID_CELLS: usize = 4096;
/// Features per job (the Web bound; Desktop/mobile already stop at 128 input rows).
pub const MAX_SAMPLE_FEATURES: usize = 5000;

/// One input feature with the planar centroid used as its position.
pub struct SampleFeature<'a> {
    pub id: &'a str,
    pub attributes: &'a Value,
    pub x: f64,
    pub y: f64,
}

/// Tool fields for an input feature (by index) or for a grid cell `[minx, miny, maxx, maxy]`.
#[derive(Debug, PartialEq)]
pub enum SampleRow {
    Feature { index: usize, fields: Value },
    Cell { bounds: [f64; 4], fields: Value },
}

#[must_use]
pub const fn handles(tool: AlgorithmId) -> bool {
    matches!(
        tool,
        AlgorithmId::Hotspot | AlgorithmId::KdeHeatmap | AlgorithmId::Idw | AlgorithmId::Kriging
    )
}

fn invalid(message: &str) -> AppError {
    AppError::validation("INVALID_PARAMETERS", message.to_owned())
}

/// Fixed decimals like the Web `round(x::numeric, 9)` of the SQL tools.
fn decimal(x: f64) -> f64 {
    (x * 1e9).round() / 1e9
}

/// A JSON number, or a plain decimal string (decimal fields are stored as strings).
#[must_use]
pub fn numeric(value: &Value) -> Option<f64> {
    let x = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let digits = s.strip_prefix('-').unwrap_or(s);
            let plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                && digits.bytes().filter(|b| *b == b'.').count() <= 1
                && !digits.starts_with('.')
                && !digits.ends_with('.')
                && !digits.is_empty();
            plain.then(|| s.parse().ok()).flatten()
        }
        _ => None,
    };
    x.filter(|x| x.is_finite())
}

/// Two-sided normal p-value erfc(|z| / sqrt 2); Numerical Recipes `erfcc` (error < 1.2e-7).
fn p_value(z: f64) -> f64 {
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.5 * x);
    let poly = -1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98
                                + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    t * (-x * x + poly).exp()
}

fn number(params: &Value, key: &str) -> Result<f64, AppError> {
    params[key]
        .as_f64()
        .ok_or_else(|| invalid(&format!("{key} is required")))
}

/// Square cells of `cell` from the lower left of the extent grown by `margin`.
struct Grid {
    x0: f64,
    y0: f64,
    cell: f64,
    cols: usize,
    rows: usize,
}

impl Grid {
    fn new(points: &[[f64; 2]], cell: f64, margin: f64) -> Result<Self, AppError> {
        if points.is_empty() {
            return Err(invalid("no numeric samples"));
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in points {
            for (k, v) in p.iter().enumerate() {
                lo[k] = lo[k].min(*v);
                hi[k] = hi[k].max(*v);
            }
        }
        let span = |k: usize| ((hi[k] - lo[k] + 2.0 * margin) / cell).ceil().max(1.0);
        let (cols, rows) = (span(0), span(1));
        if cols * rows > MAX_GRID_CELLS as f64 {
            return Err(AppError::validation(
                "PROCESSING_LIMIT",
                "grid would exceed 4096 cells; use a larger cell_size",
            ));
        }
        Ok(Self {
            x0: lo[0] - margin,
            y0: lo[1] - margin,
            cell,
            cols: cols as usize,
            rows: rows as usize,
        })
    }

    /// Bounds and centre of each cell, row by row from the lower left.
    fn cells(&self) -> Vec<([f64; 4], [f64; 2])> {
        let at = |origin: f64, k: usize| origin + k as f64 * self.cell;
        (0..self.rows)
            .flat_map(|j| (0..self.cols).map(move |i| (i, j)))
            .map(|(i, j)| {
                let b = [
                    at(self.x0, i),
                    at(self.y0, j),
                    at(self.x0, i + 1),
                    at(self.y0, j + 1),
                ];
                (b, [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0])
            })
            .collect()
    }
}

fn samples(params: &Value, features: &[SampleFeature]) -> Result<Vec<Sample>, AppError> {
    let field = params["field"]
        .as_str()
        .ok_or_else(|| invalid("field is required"))?;
    Ok(features
        .iter()
        .filter_map(|f| {
            let value = f.attributes.get(field).and_then(numeric)?;
            Some(Sample {
                x: f.x,
                y: f.y,
                value,
            })
        })
        .collect())
}

/// Getis-Ord Gi* with binary weights including the feature itself.
fn hotspot(params: &Value, features: &[SampleFeature]) -> Result<Vec<SampleRow>, AppError> {
    let field = params["field"]
        .as_str()
        .ok_or_else(|| invalid("field is required"))?;
    let values: Vec<Option<f64>> = features
        .iter()
        .map(|f| f.attributes.get(field).and_then(numeric))
        .collect();
    let used: Vec<usize> = (0..features.len())
        .filter(|&i| values[i].is_some())
        .collect();
    let x = |i: usize| values[i].unwrap_or(0.0);
    let n = used.len() as f64;
    let mean = used.iter().map(|&i| x(i)).sum::<f64>() / n;
    let s = (used.iter().map(|&i| (x(i) - mean).powi(2)).sum::<f64>() / n).sqrt();
    let d =
        |i: usize, j: usize| (features[i].x - features[j].x).hypot(features[i].y - features[j].y);
    let k_nearest = params["weights"] == "k_nearest";
    let band = params["distance"].as_f64();
    let k = params["neighbours"].as_u64().unwrap_or(8) as usize;
    let mut rows = Vec::with_capacity(features.len());
    for (i, value) in values.iter().enumerate() {
        let mut z = None;
        if value.is_some() {
            let neighbours: Vec<usize> = if k_nearest {
                let mut others: Vec<usize> = used.iter().copied().filter(|&j| j != i).collect();
                let order = |a: &usize, b: &usize| {
                    d(i, *a)
                        .total_cmp(&d(i, *b))
                        .then(features[*a].id.cmp(features[*b].id))
                };
                if others.len() > k {
                    others.select_nth_unstable_by(k, order);
                    others.truncate(k);
                }
                others.push(i);
                others
            } else {
                let band =
                    band.ok_or_else(|| invalid("distance is required for distance_band weights"))?;
                used.iter().copied().filter(|&j| d(i, j) <= band).collect()
            };
            let w = neighbours.len() as f64;
            let sum: f64 = neighbours.iter().map(|&j| x(j)).sum();
            let denominator = s * ((n * w - w * w) / (n - 1.0)).sqrt();
            let gi = (sum - mean * w) / denominator;
            // Undefined when every value is equal or every feature is a neighbour.
            if denominator > 0.0 && gi.is_finite() {
                z = Some(gi);
            }
        }
        let fields = json!({"gi_z": z.map(decimal), "gi_p": z.map(|z| decimal(p_value(z)))});
        rows.push(SampleRow::Feature { index: i, fields });
    }
    Ok(rows)
}

/// QGIS "raw" quartic kernel: sum of (1 - (d/r)^2)^2 over points closer than r to the centre.
fn kde(params: &Value, features: &[SampleFeature]) -> Result<Vec<SampleRow>, AppError> {
    let (r, cell) = (number(params, "radius")?, number(params, "cell_size")?);
    let points: Vec<[f64; 2]> = features.iter().map(|f| [f.x, f.y]).collect();
    let grid = Grid::new(&points, cell, r)?;
    Ok(grid
        .cells()
        .into_iter()
        .filter_map(|(bounds, [cx, cy])| {
            let density: f64 = points
                .iter()
                .map(|p| {
                    let q = ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)) / (r * r);
                    if q < 1.0 {
                        (1.0 - q).powi(2)
                    } else {
                        0.0
                    }
                })
                .sum();
            let density = decimal(density);
            (density > 0.0).then(|| SampleRow::Cell {
                bounds,
                fields: json!({ "density": density }),
            })
        })
        .collect())
}

fn interpolate(
    tool: AlgorithmId,
    params: &Value,
    features: &[SampleFeature],
    epsg: u32,
) -> Result<Vec<SampleRow>, AppError> {
    let samples = samples(params, features)?;
    let points: Vec<[f64; 2]> = samples.iter().map(|s| [s.x, s.y]).collect();
    let cells = Grid::new(&points, number(params, "cell_size")?, 0.0)?.cells();
    let centres: Vec<[f64; 2]> = cells.iter().map(|c| c.1).collect();
    let fields: Vec<Value> = if tool == AlgorithmId::Kriging {
        kriging_values(&samples, &centres, metres_per_unit(epsg))?
            .into_iter()
            .map(|(v, var)| json!({"value": decimal(v), "variance": decimal(var)}))
            .collect()
    } else {
        idw_values(&samples, &centres, number(params, "power")?)?
            .into_iter()
            .map(|v| json!({ "value": decimal(v) }))
            .collect()
    };
    Ok(cells
        .into_iter()
        .zip(fields)
        .map(|((bounds, _), fields)| SampleRow::Cell { bounds, fields })
        .collect())
}

/// Metres per layer-CRS unit (a degree at the equator for geographic CRSs).
fn metres_per_unit(epsg: u32) -> f64 {
    if lookup_crs(epsg).is_some_and(|p| p.unit == CrsUnit::Degree) {
        111_320.0
    } else {
        1.0
    }
}

/// Runs one sample tool over validated registry parameters on a layer in `epsg`.
pub fn run(
    tool: AlgorithmId,
    params: &Value,
    features: &[SampleFeature],
    epsg: u32,
) -> Result<Vec<SampleRow>, AppError> {
    if features.len() > MAX_SAMPLE_FEATURES {
        return Err(AppError::validation(
            "PROCESSING_LIMIT",
            "sample tools accept at most 5000 features",
        ));
    }
    match tool {
        AlgorithmId::Hotspot => hotspot(params, features),
        AlgorithmId::KdeHeatmap => kde(params, features),
        AlgorithmId::Idw | AlgorithmId::Kriging => interpolate(tool, params, features, epsg),
        _ => Err(invalid("not a sample tool")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features<'a>(
        points: &[(&'a str, f64, f64)],
        attributes: &'a [Value],
    ) -> Vec<SampleFeature<'a>> {
        points
            .iter()
            .zip(attributes)
            .map(|(&(id, x, y), attributes)| SampleFeature {
                id,
                attributes,
                x,
                y,
            })
            .collect()
    }

    fn z_and_p(rows: &[SampleRow]) -> Vec<(Value, Value)> {
        rows.iter()
            .map(|r| match r {
                SampleRow::Feature { fields, .. } => {
                    (fields["gi_z"].clone(), fields["gi_p"].clone())
                }
                SampleRow::Cell { .. } => panic!("hotspot rows are features"),
            })
            .collect()
    }

    #[test]
    fn numeric_accepts_numbers_and_plain_decimal_strings_only() {
        assert_eq!(numeric(&json!(2)), Some(2.0));
        assert_eq!(numeric(&json!("-12.50")), Some(-12.5));
        for bad in [
            json!("1e3"),
            json!(" 1"),
            json!("."),
            json!("1."),
            json!("-"),
            json!(true),
            json!(null),
        ] {
            assert_eq!(numeric(&bad), None, "{bad}");
        }
    }

    #[test]
    fn gi_star_is_sqrt3_for_two_hot_and_two_cold_pairs() {
        // n = 4, mean 5, S = 5; each pair has W = 2: z = 10 / (5 * sqrt(4/3)) = sqrt(3).
        let attributes = [
            json!({"v": 10}),
            json!({"v": "10"}),
            json!({"v": 0}),
            json!({"v": 0}),
            json!({"v": "n/a"}),
        ];
        let f = features(
            &[
                ("a", 0., 0.),
                ("b", 1., 0.),
                ("c", 10., 0.),
                ("d", 11., 0.),
                ("e", 50., 0.),
            ],
            &attributes,
        );
        let (z, p) = (1.732_050_808, 0.083_264_517);
        let band =
            json!({"field": "v", "weights": "distance_band", "distance": 1.5, "neighbours": 8});
        let knn = json!({"field": "v", "weights": "k_nearest", "distance": null, "neighbours": 1});
        for params in [band, knn] {
            let got = z_and_p(&run(AlgorithmId::Hotspot, &params, &f, 3857).unwrap());
            for (i, sign) in [1.0, 1.0, -1.0, -1.0].into_iter().enumerate() {
                assert!(
                    (got[i].0.as_f64().unwrap() - sign * z).abs() < 1e-9,
                    "{params} {got:?}"
                );
                assert!((got[i].1.as_f64().unwrap() - p).abs() < 1e-7, "{got:?}");
            }
            assert_eq!(got[4], (Value::Null, Value::Null));
        }
        // Equal values: no variance, no z.
        let flat = [json!({"v": 1}), json!({"v": 1}), json!({"v": 1})];
        let f = features(&[("a", 0., 0.), ("b", 1., 0.), ("c", 2., 0.)], &flat);
        let params =
            json!({"field": "v", "weights": "distance_band", "distance": 1.0, "neighbours": 8});
        assert!(
            z_and_p(&run(AlgorithmId::Hotspot, &params, &f, 3857).unwrap())
                .iter()
                .all(|r| r.0.is_null())
        );
    }

    #[test]
    fn kde_quartic_grid_around_one_point() {
        // Extent (0,0) grown by r = 2, cells of 2: four centres at distance sqrt 2, q = 0.5.
        let attributes = [json!({})];
        let f = features(&[("a", 0., 0.)], &attributes);
        let rows = run(
            AlgorithmId::KdeHeatmap,
            &json!({"radius": 2.0, "cell_size": 2.0}),
            &f,
            3857,
        )
        .unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0],
            SampleRow::Cell {
                bounds: [-2., -2., 0., 0.],
                fields: json!({"density": 0.25})
            }
        );
        let too_fine = run(
            AlgorithmId::KdeHeatmap,
            &json!({"radius": 2.0, "cell_size": 0.01}),
            &f,
            3857,
        );
        assert_eq!(too_fine.unwrap_err().code(), "PROCESSING_LIMIT");
    }

    #[test]
    fn idw_grid_over_two_samples() {
        // Centres (0.5, 0.5) and (1.5, 0.5); weights 1/d^2 = 2 and 0.4: 10 * 0.4 / 2.4.
        let attributes = [json!({"z": 0}), json!({"z": 10}), json!({"z": null})];
        let f = features(&[("a", 0., 0.), ("b", 2., 0.), ("c", 1., 0.)], &attributes);
        let params = json!({"field": "z", "cell_size": 1.0, "power": 2.0});
        let rows = run(AlgorithmId::Idw, &params, &f, 3857).unwrap();
        let values: Vec<Value> = rows
            .iter()
            .map(|r| match r {
                SampleRow::Cell { fields, .. } => fields["value"].clone(),
                SampleRow::Feature { .. } => panic!("idw rows are cells"),
            })
            .collect();
        assert_eq!(values, [json!(1.666_666_667), json!(8.333_333_333)]);
        let one = run(AlgorithmId::Idw, &params, &f[..1], 3857).unwrap_err();
        assert_eq!(one.code(), "INVALID_PARAMETERS");
    }

    #[test]
    fn idw_takes_vnd_prices_and_names_the_value_bound() {
        // Land prices in VND are past the preview's 1e9 bound; weights at (0.5, 0.5) are 1, 0.2.
        let attributes = [
            json!({"z": 2.5e9}),
            json!({"z": "3500000000"}),
            json!({"z": 1e16}),
        ];
        let f = features(&[("a", 0., 0.), ("b", 2., 0.), ("c", 1., 1.)], &attributes);
        let params = json!({"field": "z", "cell_size": 1.0, "power": 2.0});
        let rows = run(AlgorithmId::Idw, &params, &f[..2], 3857).unwrap();
        let SampleRow::Cell { fields, .. } = &rows[0] else {
            panic!("cell")
        };
        assert!(
            (fields["value"].as_f64().unwrap() - 3.2e9 / 1.2).abs() < 1e-3,
            "{fields}"
        );
        let err = run(AlgorithmId::Idw, &params, &f, 3857).unwrap_err();
        assert!(err.to_string().contains("between -1e15 and 1e15"), "{err}");
    }

    /// Eight points on a circle of radius 1.5 * `scale`; z rises by `rise` from west to east.
    fn ring(scale: f64, mean: f64, rise: f64) -> (Vec<(&'static str, f64, f64)>, Vec<Value>) {
        let h = 1.060_660_171_779_821_2;
        let ring = [
            (1.5, 0.),
            (h, h),
            (0., 1.5),
            (-h, h),
            (-1.5, 0.),
            (-h, -h),
            (0., -1.5),
            (h, -h),
        ];
        let ids = ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7"];
        ids.into_iter()
            .zip(ring)
            .map(|(id, (x, y))| {
                (
                    (id, x * scale, y * scale),
                    json!({"z": mean + rise * x / 3.0}),
                )
            })
            .unzip()
    }

    #[test]
    fn kriging_predicts_the_mean_at_the_centre_of_a_symmetric_ring() {
        let (points, attributes) = ring(1.0, 50.0, 20.0);
        let f = features(&points, &attributes);
        let rows = run(
            AlgorithmId::Kriging,
            &json!({"field": "z", "cell_size": 1.0}),
            &f,
            3857,
        )
        .unwrap();
        assert_eq!(rows.len(), 9);
        let SampleRow::Cell { bounds, fields } = &rows[4] else {
            panic!("cell")
        };
        assert_eq!(bounds, &[-0.5, -0.5, 0.5, 0.5]);
        assert!(
            (fields["value"].as_f64().unwrap() - 50.0).abs() < 1e-6,
            "{fields}"
        );
        assert!(fields["variance"].as_f64().unwrap() >= 0.0);
        assert!(run(
            AlgorithmId::Kriging,
            &json!({"field": "z", "cell_size": 1.0}),
            &f[..5],
            3857
        )
        .is_err());
    }

    #[test]
    fn kriging_bounds_follow_value_magnitude_and_crs_unit() {
        // VND-sized values: semivariances of 2e20 are past the preview's 1e18 sill bound.
        let (points, attributes) = ring(1.0, 5e10, 2e10);
        let f = features(&points, &attributes);
        let params = json!({"field": "z", "cell_size": 1.0});
        let rows = run(AlgorithmId::Kriging, &params, &f, 3857).unwrap();
        let SampleRow::Cell { fields, .. } = &rows[4] else {
            panic!("cell")
        };
        assert!(
            (fields["value"].as_f64().unwrap() / 5e10 - 1.0).abs() < 1e-8,
            "{fields}"
        );
        // Neighbours 50 m (4.5e-4 degrees) apart in EPSG:4326 clear the 1 mm pair floor; the
        // same numbers in metres do not.
        let degrees = 50.0 / 111_320.0 / 1.148_050_297;
        let (points, attributes) = ring(degrees, 50.0, 20.0);
        let f = features(&points, &attributes);
        let params = json!({"field": "z", "cell_size": degrees});
        assert!(run(AlgorithmId::Kriging, &params, &f, 4326).is_ok());
        let err = run(AlgorithmId::Kriging, &params, &f, 3857).unwrap_err();
        assert!(err.to_string().contains("at least 1 mm apart"), "{err}");
    }

    #[test]
    fn kriging_takes_256_samples_and_refuses_257() {
        // FR-010: a 16 x 16 grid 10 m apart plus one more row point; z rises west to east.
        let (points, attributes): (Vec<_>, Vec<_>) = (0..257_u32)
            .map(|i| {
                let x = f64::from(i % 16) * 10.0;
                let jitter = f64::from(i * 7 % 5) / 5.0;
                (
                    ("s", x, f64::from(i / 16) * 10.0),
                    json!({"z": x / 10.0 + jitter}),
                )
            })
            .unzip();
        let f = features(&points, &attributes);
        let params = json!({"field": "z", "cell_size": 50.0});
        let rows = run(AlgorithmId::Kriging, &params, &f[..256], 3857).unwrap();
        assert_eq!(rows.len(), 9);
        let err = run(AlgorithmId::Kriging, &params, &f, 3857).unwrap_err();
        assert_eq!(err.code(), "INVALID_PARAMETERS");
        assert!(
            err.to_string()
                .contains("kriging needs 6 to 256 numeric samples, found 257"),
            "{err}"
        );
    }
}
