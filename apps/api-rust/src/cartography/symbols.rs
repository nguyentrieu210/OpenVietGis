//! SPEC 093: map symbols shared with the Web client (`apps/frontend/src/symbology/symbols.ts`):
//! marker shapes, fill hatches, dash patterns and layer blend modes for the print renderer.
//! Both surfaces (raster canvas and vector PDF page) draw them through `Surface`.

use ovg_core::AppError;
use serde_json::{Map, Value};

use super::renderer::{clip_segment, Surface};

/// Marker parts in a 24-unit box: `f` fills with the symbol colour, `h` fills white and `s`
/// strokes the symbol colour 2 units wide. A white 3-unit halo is stroked under every part.
pub(crate) type MarkerPart = (u8, &'static str);

const C9: &str =
    "M12 3C16.97 3 21 7.03 21 12C21 16.97 16.97 21 12 21C7.03 21 3 16.97 3 12C3 7.03 7.03 3 12 3Z";
const C8: &str =
    "M12 4C16.42 4 20 7.58 20 12C20 16.42 16.42 20 12 20C7.58 20 4 16.42 4 12C4 7.58 7.58 4 12 4Z";
const C5: &str =
    "M12 7C14.76 7 17 9.24 17 12C17 14.76 14.76 17 12 17C9.24 17 7 14.76 7 12C7 9.24 9.24 7 12 7Z";
const C35: &str = "M12 8.5C13.93 8.5 15.5 10.07 15.5 12C15.5 13.93 13.93 15.5 12 15.5C10.07 15.5 8.5 13.93 8.5 12C8.5 10.07 10.07 8.5 12 8.5Z";
const C25: &str = "M12 9.5C13.38 9.5 14.5 10.62 14.5 12C14.5 13.38 13.38 14.5 12 14.5C10.62 14.5 9.5 13.38 9.5 12C9.5 10.62 10.62 9.5 12 9.5Z";

pub(crate) const MARKERS: &[(&str, &[MarkerPart])] = &[
    ("circle", &[(b'f', C9)]),
    ("square", &[(b'f', "M4 4H20V20H4Z")]),
    ("triangle", &[(b'f', "M12 3L21 20H3Z")]),
    ("diamond", &[(b'f', "M12 2L22 12L12 22L2 12Z")]),
    (
        "star",
        &[(
            b'f',
            "M12 2L14.9 8.6L22 9.3L16.6 14L18.2 21L12 17.3L5.8 21L7.4 14L2 9.3L9.1 8.6Z",
        )],
    ),
    ("cross", &[(b's', "M12 3V21M3 12H21")]),
    ("x", &[(b's', "M5 5L19 19M19 5L5 19")]),
    (
        "survey-control",
        &[
            (b'h', "M12 3L21 19H3Z"),
            (b's', "M12 3L21 19H3Z"),
            (b'f', "M12 11.5C13.1 11.5 14 12.4 14 13.5C14 14.6 13.1 15.5 12 15.5C10.9 15.5 10 14.6 10 13.5C10 12.4 10.9 11.5 12 11.5Z"),
        ],
    ),
    (
        "benchmark",
        &[
            (b'h', C8),
            (b's', C8),
            (b'f', "M12 4C16.42 4 20 7.58 20 12H4C4 7.58 7.58 4 12 4Z"),
        ],
    ),
    (
        "boundary-mark",
        &[(b'h', "M5 5H19V19H5Z"), (b's', "M5 5H19V19H5Z"), (b'f', C25)],
    ),
    ("parcel-corner", &[(b'h', C5), (b's', C5)]),
    (
        "gnss",
        &[(b'h', C9), (b's', C9), (b'f', "M12 6L17.5 16H6.5Z")],
    ),
    ("traverse", &[(b'h', C8), (b's', C8), (b'f', C25)]),
    (
        "power-pole",
        &[(b's', "M12 3V21M6 7H18"), (b'h', C35), (b's', C35)],
    ),
    ("well", &[(b'f', C8), (b'h', C35)]),
    (
        "tree",
        &[
            (b's', "M12 13V21"),
            (b'f', "M12 3C14.76 3 17 5.24 17 8C17 10.76 14.76 13 12 13C9.24 13 7 10.76 7 8C7 5.24 9.24 3 12 3Z"),
        ],
    ),
];

/// Hatch directions in page pixels (y down): 0° horizontal, 90° vertical, -45° is "/", 45° is "\".
pub(crate) const FILL_PATTERNS: &[(&str, &[f64])] = &[
    ("solid", &[]),
    ("none", &[]),
    ("horizontal", &[0.0]),
    ("vertical", &[90.0]),
    ("diagonal-up", &[-45.0]),
    ("diagonal-down", &[45.0]),
    ("cross", &[0.0, 90.0]),
    ("diagonal-cross", &[45.0, -45.0]),
    ("dots", &[]),
];

/// Dash and gap lengths in line widths.
pub(crate) const LINE_DASHES: &[(&str, &[f64])] = &[
    ("solid", &[]),
    ("dash", &[4.0, 3.0]),
    ("dot", &[1.0, 2.0]),
    ("dash-dot", &[4.0, 2.0, 1.0, 2.0]),
    ("dash-dot-dot", &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0]),
    ("long-dash", &[8.0, 3.0]),
];

/// Separable PDF blend modes; the raster canvas applies the same formulas per channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
}

pub(crate) const BLEND_MODES: &[(&str, Blend)] = &[
    ("normal", Blend::Normal),
    ("multiply", Blend::Multiply),
    ("screen", Blend::Screen),
    ("overlay", Blend::Overlay),
    ("darken", Blend::Darken),
    ("lighten", Blend::Lighten),
];

impl Blend {
    /// Blended source colour over `dst`; alpha compositing is applied afterwards by the caller.
    pub(crate) fn apply(self, dst: [u8; 3], src: [u8; 3]) -> [u8; 3] {
        let mix = |d: u8, s: u8| -> u8 {
            let (d, s) = (u16::from(d), u16::from(s));
            let out = match self {
                Self::Normal => s,
                Self::Multiply => d * s / 255,
                Self::Screen => 255 - (255 - d) * (255 - s) / 255,
                Self::Overlay if d < 128 => 2 * d * s / 255,
                Self::Overlay => 255 - 2 * (255 - d) * (255 - s) / 255,
                Self::Darken => d.min(s),
                Self::Lighten => d.max(s),
            };
            out as u8
        };
        [
            mix(dst[0], src[0]),
            mix(dst[1], src[1]),
            mix(dst[2], src[2]),
        ]
    }
}

fn lookup<T: Copy>(
    table: &'static [(&'static str, T)],
    value: Option<&Value>,
) -> Option<(&'static str, T)> {
    let name = value?.as_str()?;
    table.iter().find(|(id, _)| *id == name).copied()
}

/// Symbol options of one layer, read from its stored style. Unknown values draw the plain symbol.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LayerSymbol {
    pub(crate) marker: Option<&'static [MarkerPart]>,
    /// `None` is a solid fill.
    pub(crate) pattern: Option<&'static str>,
    pub(crate) dash: &'static [f64],
    pub(crate) blend: Blend,
}

impl LayerSymbol {
    pub(crate) fn from_style(style: Option<&Value>) -> Self {
        let spec = style.and_then(|s| s.get("style_spec"));
        let get = |key: &str| spec.and_then(|s| s.get(key));
        Self {
            marker: lookup(MARKERS, get("marker"))
                .filter(|(id, _)| *id != "circle")
                .map(|(_, parts)| parts),
            pattern: lookup(FILL_PATTERNS, get("fill_pattern"))
                .map(|(id, _)| id)
                .filter(|id| *id != "solid"),
            dash: lookup(LINE_DASHES, get("line_dash"))
                .map(|(_, dash)| dash)
                .unwrap_or_default(),
            blend: lookup(BLEND_MODES, get("blend_mode")).map_or(Blend::Normal, |(_, b)| b),
        }
    }
}

/// Copies the optional SPEC 093 symbol keys into a validated style spec; unknown names fail closed.
pub(crate) fn clean_symbol_keys(
    input: &Map<String, Value>,
    clean: &mut Value,
) -> Result<(), AppError> {
    let tables = [
        (
            "marker",
            MARKERS.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        ),
        (
            "fill_pattern",
            FILL_PATTERNS.iter().map(|(id, _)| *id).collect(),
        ),
        ("line_dash", LINE_DASHES.iter().map(|(id, _)| *id).collect()),
        (
            "blend_mode",
            BLEND_MODES.iter().map(|(id, _)| *id).collect(),
        ),
    ];
    for (key, allowed) in tables {
        let Some(value) = input.get(key).filter(|value| !value.is_null()) else {
            continue;
        };
        let name = value
            .as_str()
            .filter(|name| allowed.contains(name))
            .ok_or_else(|| {
                AppError::validation(
                    "INVALID_STYLE",
                    format!("{key} must be one of: {}", allowed.join(", ")),
                )
            })?;
        clean[key] = Value::from(name);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PathOp {
    Move(f64, f64),
    Line(f64, f64),
    Cubic([f64; 6]),
    Close,
}

/// Parses the absolute `M L H V C Z` subset of the marker catalogue (pinned by a test) and
/// places the 24-unit box as a `size`-pixel square centred on (`cx`, `cy`).
pub(crate) fn marker_path(d: &str, cx: f64, cy: f64, size: f64) -> Vec<PathOp> {
    let k = size / 24.0;
    let at = |x: f64, y: f64| (cx + (x - 12.0) * k, cy + (y - 12.0) * k);
    let mut ops = Vec::new();
    let mut current = (0.0, 0.0);
    let mut rest = d;
    while let Some(command) = rest.chars().next() {
        rest = &rest[command.len_utf8()..];
        let end = rest
            .find(|c: char| c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let n: Vec<f64> = rest[..end]
            .split_whitespace()
            .filter_map(|token| token.parse().ok())
            .collect();
        rest = &rest[end..];
        match (command, n.as_slice()) {
            ('M', &[x, y]) => current = (x, y),
            ('L', &[x, y]) => current = (x, y),
            ('H', &[x]) => current.0 = x,
            ('V', &[y]) => current.1 = y,
            ('C', &[x1, y1, x2, y2, x, y]) => {
                let ((a, b), (c, e), (f, g)) = (at(x1, y1), at(x2, y2), at(x, y));
                ops.push(PathOp::Cubic([a, b, c, e, f, g]));
                current = (x, y);
                continue;
            }
            ('Z', []) => {
                ops.push(PathOp::Close);
                continue;
            }
            _ => continue,
        }
        let (x, y) = at(current.0, current.1);
        ops.push(if command == 'M' {
            PathOp::Move(x, y)
        } else {
            PathOp::Line(x, y)
        });
    }
    ops
}

/// Polylines of a path with cubic segments flattened; `Close` repeats the subpath start.
pub(crate) fn flatten(path: &[PathOp]) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    for op in path {
        match *op {
            PathOp::Move(x, y) => out.push(vec![(x, y)]),
            PathOp::Line(x, y) => out.last_mut().into_iter().for_each(|l| l.push((x, y))),
            PathOp::Cubic([x1, y1, x2, y2, x, y]) => {
                let Some(line) = out.last_mut() else { continue };
                let Some(&(x0, y0)) = line.last() else {
                    continue;
                };
                for i in 1..=8 {
                    let t = f64::from(i) / 8.0;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    line.push((
                        a * x0 + b * x1 + c * x2 + d * x,
                        a * y0 + b * y1 + c * y2 + d * y,
                    ));
                }
            }
            PathOp::Close => {
                if let Some(line) = out.last_mut() {
                    if let Some(&first) = line.first() {
                        line.push(first);
                    }
                }
            }
        }
    }
    out
}

const WHITE: [u8; 3] = [255, 255, 255];

/// Draws one catalogue marker `size` pixels wide: white halo first, then the parts in order.
pub(crate) fn draw_marker<S: Surface + ?Sized>(
    surface: &mut S,
    parts: &[MarkerPart],
    (cx, cy): (f64, f64),
    size: f64,
    color: [u8; 3],
    clip: Option<[i32; 4]>,
) {
    let k = size / 24.0;
    let paths: Vec<(u8, Vec<PathOp>)> = parts
        .iter()
        .map(|&(mode, d)| (mode, marker_path(d, cx, cy, size)))
        .collect();
    for (_, path) in &paths {
        surface.stroke_path(path, WHITE, 3.0 * k, clip);
    }
    for (mode, path) in &paths {
        match mode {
            b's' => surface.stroke_path(path, color, 2.0 * k, clip),
            b'h' => surface.fill_path(path, WHITE, clip),
            _ => surface.fill_path(path, color, clip),
        }
    }
}

/// Pieces of a polyline that are "on" for a dash pattern in line widths. Segments are clipped
/// first (the phase still advances over hidden parts), so off-page geometry costs no pieces.
pub(crate) fn dash_segments(
    pts: &[(f64, f64)],
    dash: &[f64],
    width: f64,
    clip: Option<[i32; 4]>,
) -> Vec<[(f64, f64); 2]> {
    if dash.is_empty() {
        return pts.windows(2).map(|w| [w[0], w[1]]).collect();
    }
    let unit = width.max(1.0);
    let period: f64 = dash.iter().sum::<f64>() * unit;
    let rect = clip.map(|[x0, y0, x1, y1]| {
        [
            f64::from(x0) - unit,
            f64::from(y0) - unit,
            f64::from(x1) + unit,
            f64::from(y1) + unit,
        ]
    });
    let lerp =
        |a: (f64, f64), b: (f64, f64), t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let mut phase = 0.0_f64;
    let mut out = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        if !len.is_finite() || len == 0.0 {
            continue;
        }
        let (t0, t1) = match rect {
            None => (0.0, len),
            Some(r) => match clip_segment(a.0, a.1, b.0, b.1, r) {
                Some((x0, y0, x1, y1)) => ((x0 - a.0).hypot(y0 - a.1), (x1 - a.0).hypot(y1 - a.1)),
                None => {
                    phase = (phase + len) % period;
                    continue;
                }
            },
        };
        let (mut t, mut p) = (t0, (phase + t0) % period);
        while t < t1 {
            let (mut start, mut i) = (0.0, 0);
            while i + 1 < dash.len() && start + dash[i] * unit <= p {
                start += dash[i] * unit;
                i += 1;
            }
            let end = (t + (start + dash[i] * unit - p).max(1e-6)).min(t1);
            if i % 2 == 0 {
                out.push([lerp(a, b, t / len), lerp(a, b, end / len)]);
            }
            p = (p + end - t) % period;
            t = end;
        }
        phase = (phase + len) % period;
    }
    out
}

/// Even-odd interior of `rings` cut by parallel lines `spacing` apart at `angle` degrees,
/// limited to the clip. Lines sit on a page-wide grid so neighbouring polygons line up.
fn scan(
    rings: &[&[(f64, f64)]],
    angle: f64,
    spacing: f64,
    offset: f64,
    clip: [i32; 4],
) -> Vec<[(f64, f64); 2]> {
    let (sin, cos) = angle.to_radians().sin_cos();
    let to_uv = |(x, y): (f64, f64)| (x * cos + y * sin, -x * sin + y * cos);
    let from_uv = |u: f64, v: f64| (u * cos - v * sin, u * sin + v * cos);
    let [x0, y0, x1, y1] = clip.map(f64::from);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for corner in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let v = to_uv(corner).1;
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let (mut plo, mut phi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in rings.iter().flat_map(|r| r.iter()) {
        let v = to_uv(p).1;
        plo = plo.min(v);
        phi = phi.max(v);
    }
    let (lo, hi) = (lo.max(plo), hi.min(phi));
    if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut xs = Vec::new();
    for k in ((lo / spacing - offset).ceil() as i64)..=((hi / spacing - offset).floor() as i64) {
        let v = (k as f64 + offset) * spacing;
        xs.clear();
        for ring in rings {
            for i in 0..ring.len() {
                let (ua, va) = to_uv(ring[i]);
                let (ub, vb) = to_uv(ring[(i + 1) % ring.len()]);
                if (va <= v && vb > v) || (vb <= v && va > v) {
                    xs.push(ua + (v - va) * (ub - ua) / (vb - va));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.chunks_exact(2) {
            out.push([from_uv(pair[0], v), from_uv(pair[1], v)]);
        }
    }
    out
}

/// Fills `rings` with a hatch or dot pattern instead of a solid colour.
pub(crate) fn hatch_polygon<S: Surface + ?Sized>(
    surface: &mut S,
    rings: &[&[(f64, f64)]],
    pattern: &str,
    color: [u8; 3],
    spacing: f64,
    clip: [i32; 4],
) {
    if pattern == "dots" {
        let radius = (spacing / 6.0).round().max(1.0) as i32;
        let (left, right) = (f64::from(clip[0]), f64::from(clip[2]));
        for [a, b] in scan(rings, 0.0, spacing, 0.5, clip) {
            let first = (a.0.max(left) / spacing - 0.5).ceil() as i64;
            let last = (b.0.min(right) / spacing - 0.5).floor() as i64;
            for j in first..=last {
                surface.fill_circle(
                    (j as f64 + 0.5) * spacing,
                    a.1,
                    radius,
                    color,
                    255,
                    Some(clip),
                );
            }
        }
        return;
    }
    let angles = FILL_PATTERNS
        .iter()
        .find(|(id, _)| *id == pattern)
        .map(|(_, angles)| *angles)
        .unwrap_or_default();
    for &angle in angles {
        for [a, b] in scan(rings, angle, spacing, 0.0, clip) {
            surface.draw_line(a.0, a.1, b.0, b.1, color, 1, Some(clip));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEB: &str = include_str!("../../../frontend/src/symbology/symbols.ts");

    #[test]
    fn catalogue_matches_the_web_symbols() {
        let block = &WEB[WEB.find("export const MARKERS={").unwrap()..];
        let block = &block[..block.find("\n}").unwrap()];
        assert_eq!(block.matches(":{label:").count(), MARKERS.len());
        for (id, parts) in MARKERS {
            let key = if id.contains('-') {
                format!("\"{id}\":{{label:")
            } else {
                format!(" {id}:{{label:")
            };
            assert!(block.contains(&key), "{id} missing in symbols.ts");
            for (mode, d) in *parts {
                assert!(WEB.contains(d), "{id} path differs from symbols.ts");
                assert!(b"fhs".contains(mode));
                // Every command letter becomes exactly one path operation.
                let letters = d.chars().filter(char::is_ascii_alphabetic).count();
                assert_eq!(marker_path(d, 12.0, 12.0, 24.0).len(), letters, "{id}: {d}");
            }
        }
        for (id, _) in FILL_PATTERNS {
            assert!(
                WEB.contains(&format!("{id}:")) || WEB.contains(&format!("\"{id}\":")),
                "{id}"
            );
        }
        for (id, dash) in LINE_DASHES {
            let list = dash
                .iter()
                .map(|n| format!("{n}"))
                .collect::<Vec<_>>()
                .join(",");
            assert!(
                WEB.contains(&format!("dash:[{list}]")) || dash.is_empty(),
                "{id}"
            );
        }
    }

    #[test]
    fn marker_paths_place_the_box_on_the_anchor() {
        let ops = marker_path("M4 4H20V20H4Z", 100.0, 50.0, 48.0);
        assert_eq!(
            ops,
            vec![
                PathOp::Move(84.0, 34.0),
                PathOp::Line(116.0, 34.0),
                PathOp::Line(116.0, 66.0),
                PathOp::Line(84.0, 66.0),
                PathOp::Close
            ]
        );
        let circle = flatten(&marker_path(C9, 0.0, 0.0, 24.0));
        assert_eq!(circle.len(), 1);
        for &(x, y) in &circle[0] {
            assert!((x.hypot(y) - 9.0).abs() < 0.1, "{x},{y}");
        }
    }

    #[test]
    fn style_symbols_validate_against_allow_lists() {
        let input = serde_json::from_value::<Map<String, Value>>(serde_json::json!({
            "marker": "boundary-mark", "fill_pattern": "diagonal-up", "line_dash": "dash-dot", "blend_mode": "multiply"
        }))
        .unwrap();
        let mut clean = serde_json::json!({});
        clean_symbol_keys(&input, &mut clean).unwrap();
        let symbol = LayerSymbol::from_style(Some(&serde_json::json!({ "style_spec": clean })));
        assert!(symbol.marker.is_some());
        assert_eq!(symbol.pattern, Some("diagonal-up"));
        assert_eq!(symbol.dash, &[4.0, 2.0, 1.0, 2.0]);
        assert_eq!(symbol.blend, Blend::Multiply);
        for bad in [
            serde_json::json!({"marker": "skull"}),
            serde_json::json!({"fill_pattern": "__proto__"}),
            serde_json::json!({"line_dash": 3}),
            serde_json::json!({"blend_mode": "hue"}),
        ] {
            let input = serde_json::from_value::<Map<String, Value>>(bad).unwrap();
            let error = clean_symbol_keys(&input, &mut serde_json::json!({})).unwrap_err();
            assert_eq!(error.code(), "INVALID_STYLE");
        }
        // Stored styles from before SPEC 093 (or with tampered values) draw the plain symbol.
        let plain =
            LayerSymbol::from_style(Some(&serde_json::json!({"style_spec": {"marker": "nope"}})));
        assert!(plain.marker.is_none() && plain.pattern.is_none() && plain.dash.is_empty());
        assert_eq!(plain.blend, Blend::Normal);
    }

    #[test]
    fn blend_formulas_match_pdf_separable_modes() {
        let (d, s) = ([200, 100, 0], [100, 200, 255]);
        assert_eq!(Blend::Normal.apply(d, s), s);
        assert_eq!(Blend::Multiply.apply(d, s), [78, 78, 0]);
        assert_eq!(Blend::Screen.apply(d, s), [222, 222, 255]);
        assert_eq!(Blend::Darken.apply(d, s), [100, 100, 0]);
        assert_eq!(Blend::Lighten.apply(d, s), [200, 200, 255]);
        assert_eq!(Blend::Overlay.apply(d, s), [189, 156, 0]);
    }

    #[test]
    fn dashes_keep_their_phase_across_vertices_and_hidden_parts() {
        // 4 on / 3 off at width 1 along 0..20 split at x=6: on 0–4, 7–11, 14–18.
        let pieces = dash_segments(
            &[(0.0, 0.0), (6.0, 0.0), (20.0, 0.0)],
            &[4.0, 3.0],
            1.0,
            None,
        );
        let round = |v: f64| (v * 1e6).round() / 1e6;
        let xs: Vec<(f64, f64)> = pieces
            .iter()
            .map(|[a, b]| (round(a.0), round(b.0)))
            .collect();
        assert_eq!(xs, vec![(0.0, 4.0), (7.0, 11.0), (14.0, 18.0)]);
        // A segment a million pixels long costs only the pieces inside the clip.
        let far = dash_segments(
            &[(-1.0e6, 5.0), (1.0e6, 5.0)],
            &[1.0, 2.0],
            1.0,
            Some([0, 0, 99, 9]),
        );
        assert!(far.len() <= 36, "{}", far.len());
        assert!(far
            .iter()
            .all(|[a, b]| a.0 >= -1.0 && b.0 <= 100.0 && b.0 > a.0));
        assert_eq!(
            dash_segments(&[(0.0, 0.0), (1.0, 1.0)], &[], 2.0, None).len(),
            1
        );
    }

    #[test]
    fn hatches_cover_only_the_interior_and_line_up() {
        let square: &[(f64, f64)] = &[(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (0.0, 80.0)];
        let hole: &[(f64, f64)] = &[(30.0, 30.0), (50.0, 30.0), (50.0, 50.0), (30.0, 50.0)];
        let rows = scan(&[square, hole], 0.0, 8.0, 0.0, [0, 0, 1000, 1000]);
        // y = 0, 8, …, 72 (80 is the open top edge); rows 32, 40 and 48 split around the hole.
        assert_eq!(rows.len(), 10 + 3);
        assert!(rows.iter().all(|[a, b]| a.1 == b.1 && a.1 % 8.0 == 0.0));
        let diagonal = scan(&[square], -45.0, 8.0, 0.0, [0, 0, 1000, 1000]);
        assert!(!diagonal.is_empty());
        for [a, b] in &diagonal {
            // "/" strokes run up and to the right on a y-down page.
            assert!((b.0 - a.0) * (b.1 - a.1) < 0.0 || a == b);
        }
        assert!(scan(&[square], 0.0, 8.0, 0.0, [200, 200, 300, 300]).is_empty());
    }
}
