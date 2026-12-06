//! Pure-Rust cartographic print renderer for 150/300 DPI PNG and PDF outputs.
//!
//! Preserves exact physical page dimensions (`A0..A4`), aspect-preserving scale
//! math, symbology (single/categorical/range), polygon holes, multi-geometries,
//! labels, legend overflow checks, north arrow, scale bar, and attribution.
//! SPEC 093: one drawing pass feeds either the raster `Canvas` (PNG) or a vector
//! PDF page through `Surface`; layers may carry markers, hatches, dashes and blend modes.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use ab_glyph_rasterizer::{point, Point, Rasterizer};
use ovg_core::AppError;
use ovg_storage::cartography::PrintLayerSnapshot;
use serde_json::{json, Value};
use skrifa::{DrawMemory, Font, GlyphId, PathSink, ScalerFont};

use super::pdf::PdfBook;
use super::symbols::{
    dash_segments, draw_marker, flatten, hatch_polygon, Blend, LayerSymbol, PathOp,
};
use super::{pythonish_str, Orientation, PaperSize, PrintFormat};

/// SPEC 093: server atlas page cap; pages are also bounded by the PDF output limit and the
/// atlas work budget in `mod.rs`.
pub(crate) const ATLAS_MAX_PAGES: usize = 500;

#[derive(Debug, Clone)]
pub(crate) struct PrintFrameMetrics {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) margin: i32,
    pub(crate) map_x0: i32,
    pub(crate) map_y0: i32,
    pub(crate) map_x1: i32,
    pub(crate) map_y1: i32,
    pub(crate) map_w: i32,
    pub(crate) map_h: i32,
    pub(crate) min_x: f64,
    pub(crate) min_y: f64,
    pub(crate) scale_px: f64,
    pub(crate) pad_x: f64,
    pub(crate) pad_y: f64,
    pub(crate) effective_extent: Value,
    pub(crate) ground_width_m: f64,
    pub(crate) scale_denominator: i32,
    pub(crate) scale_accuracy_note: String,
}

pub(crate) struct RenderedMap {
    pub(crate) bytes: Vec<u8>,
}

pub(crate) fn paper_dimensions_px(
    paper_size: PaperSize,
    orientation: Orientation,
    dpi: u16,
) -> Result<(u32, u32), AppError> {
    if !matches!(dpi, 150 | 300) {
        return Err(AppError::validation(
            "INVALID_DPI",
            "dpi must be 150 or 300",
        ));
    }
    if matches!(paper_size, PaperSize::A0 | PaperSize::A1 | PaperSize::A2) && dpi != 150 {
        return Err(AppError::validation(
            "INVALID_DPI",
            "Large paper formats require 150 dpi",
        ));
    }
    let (mut mm_w, mut mm_h) = match paper_size {
        PaperSize::A4 => (210.0_f64, 297.0_f64),
        PaperSize::A3 => (297.0, 420.0),
        PaperSize::A2 => (420.0, 594.0),
        PaperSize::A1 => (594.0, 841.0),
        PaperSize::A0 => (841.0, 1189.0),
    };
    if orientation == Orientation::Landscape {
        std::mem::swap(&mut mm_w, &mut mm_h);
    }
    let px_w = ((mm_w / 25.4) * f64::from(dpi)).round() as u32;
    let px_h = ((mm_h / 25.4) * f64::from(dpi)).round() as u32;
    Ok((px_w, px_h))
}

fn format_with_commas(value: i32) -> String {
    let raw = value.to_string();
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() + 4);
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (bytes.len() - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Ground metres per CRS unit near `mid_y`, and how the resulting scale should be read.
fn meters_per_unit(crs_code: i32, mid_y: f64) -> (f64, &'static str) {
    if matches!(crs_code, 4326 | 4756) {
        (
            111_320.0 * mid_y.to_radians().cos().abs().max(0.001),
            "approximate ground scale at extent center",
        )
    } else if crs_code == 3857 {
        (
            1.0 / (mid_y / 6_378_137.0).cosh(),
            "approximate ground scale at extent center (Web Mercator)",
        )
    } else {
        (1.0, "approximate projected grid scale, not ground distance")
    }
}

/// Without `fixed_scale` the extent plus an 8% margin is fitted to the frame. With it (SPEC 093)
/// the frame is centred on the extent and sized so the map is drawn at exactly 1:`fixed_scale`.
pub(crate) fn describe_print_frame(
    paper_size: PaperSize,
    orientation: Orientation,
    dpi: u16,
    crs_code: i32,
    show_legend: bool,
    extent: &BTreeMap<String, f64>,
    fixed_scale: Option<u32>,
) -> Result<PrintFrameMetrics, AppError> {
    let (width, height) = paper_dimensions_px(paper_size, orientation, dpi)?;
    let w_i = width as i32;
    let h_i = height as i32;
    let margin = 40.max(w_i / 25);
    let header_h = 60.max(h_i / 14);
    let footer_h = 70.max(h_i / 12);
    let legend_w = if show_legend { w_i / 4 } else { 0 };

    let map_x0 = margin;
    let map_y0 = margin + header_h;
    let map_x1 = w_i - margin - legend_w - if show_legend { margin / 2 } else { 0 };
    let map_y1 = h_i - margin - footer_h;
    let map_w = 100.max(map_x1 - map_x0);
    let map_h = 100.max(map_y1 - map_y0);

    let mut min_x = extent["min_x"];
    let mut min_y = extent["min_y"];
    let mut max_x = extent["max_x"];
    let mut max_y = extent["max_y"];
    if let Some(scale) = fixed_scale {
        let (cx, cy) = ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
        // CRS units covered by one page pixel at 1:scale.
        let units = f64::from(scale) * 0.0254 / f64::from(dpi) / meters_per_unit(crs_code, cy).0;
        let (half_w, half_h) = (
            f64::from(map_w) * units / 2.0,
            f64::from(map_h) * units / 2.0,
        );
        (min_x, max_x, min_y, max_y) = (cx - half_w, cx + half_w, cy - half_h, cy + half_h);
        if ![min_x, max_x, min_y, max_y].iter().all(|v| v.is_finite())
            || min_x >= max_x
            || min_y >= max_y
        {
            return Err(AppError::validation(
                "INVALID_SCALE",
                "scale_denominator does not give a drawable frame for this extent",
            ));
        }
    } else {
        let span_x = (max_x - min_x).max(1e-6);
        let span_y = (max_y - min_y).max(1e-6);
        min_x -= span_x * 0.08;
        max_x += span_x * 0.08;
        min_y -= span_y * 0.08;
        max_y += span_y * 0.08;
    }
    let span_x = max_x - min_x;
    let span_y = max_y - min_y;

    let scale_px = (f64::from(map_w) / span_x).min(f64::from(map_h) / span_y);
    let pad_x = (f64::from(map_w) - span_x * scale_px) / 2.0;
    let pad_y = (f64::from(map_h) - span_y * scale_px) / 2.0;

    let map_width_meters_paper = (f64::from(map_w) / f64::from(dpi)) * 0.0254;
    let frame_units = f64::from(map_w) / scale_px;
    let (unit_m, scale_reference) = meters_per_unit(crs_code, (min_y + max_y) / 2.0);
    let ground_width_m = frame_units * unit_m;
    let scale_denom = (ground_width_m / map_width_meters_paper.max(1e-4))
        .round()
        .clamp(1.0, f64::from(i32::MAX)) as i32;
    let scale_note = format!(
        "Scale 1:{} in EPSG:{crs_code} ({dpi} DPI): {scale_reference}. \
         Cartographic output only; not survey-grade.",
        format_with_commas(scale_denom)
    );

    Ok(PrintFrameMetrics {
        width,
        height,
        margin,
        map_x0,
        map_y0,
        map_x1,
        map_y1,
        map_w,
        map_h,
        min_x,
        min_y,
        scale_px,
        pad_x,
        pad_y,
        effective_extent: json!({
            "min_x": min_x - pad_x / scale_px,
            "min_y": min_y - pad_y / scale_px,
            "max_x": max_x + pad_x / scale_px,
            "max_y": max_y + pad_y / scale_px,
        }),
        ground_width_m,
        scale_denominator: scale_denom,
        scale_accuracy_note: scale_note,
    })
}

fn hex_to_rgb(hex: &str) -> [u8; 3] {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return [37, 99, 235];
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(37);
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(99);
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(235);
    [r, g, b]
}

fn resolve_feature_color(style: Option<&Value>, attributes: &Value) -> (String, String) {
    let Some(style) = style else {
        return ("#2563eb".to_owned(), "#1e3a8a".to_owned());
    };
    let mode = style
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("single");
    let spec = style.get("style_spec");
    match mode {
        "single" => {
            let fill = spec
                .and_then(|s| s.get("fill_color"))
                .and_then(Value::as_str)
                .unwrap_or("#2563eb");
            let stroke = spec
                .and_then(|s| s.get("stroke_color"))
                .and_then(Value::as_str)
                .unwrap_or("#1e3a8a");
            (fill.to_owned(), stroke.to_owned())
        }
        "categorical" => {
            let field = spec
                .and_then(|s| s.get("field"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let val_str = pythonish_str(attributes.get(field).unwrap_or(&Value::Null));
            if let Some(cats) = spec
                .and_then(|s| s.get("categories"))
                .and_then(Value::as_array)
            {
                for cat in cats {
                    if pythonish_str(cat.get("value").unwrap_or(&Value::Null)) == val_str {
                        let color = cat
                            .get("color")
                            .and_then(Value::as_str)
                            .unwrap_or("#2563eb");
                        return (color.to_owned(), "#111827".to_owned());
                    }
                }
            }
            let fallback = spec
                .and_then(|s| s.get("default_color"))
                .and_then(Value::as_str)
                .unwrap_or("#9ca3af");
            (fallback.to_owned(), "#111827".to_owned())
        }
        "range" => {
            let field = spec
                .and_then(|s| s.get("field"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let num = attributes.get(field).and_then(py_float);
            if let Some(num) = num.filter(|n| n.is_finite()) {
                if let Some(breaks) = spec.and_then(|s| s.get("breaks")).and_then(Value::as_array) {
                    for brk in breaks {
                        let lo = brk.get("min").and_then(py_float);
                        let hi = brk.get("max").and_then(py_float);
                        if let (Some(lo), Some(hi)) = (lo, hi) {
                            if lo <= num && num <= hi {
                                let color = brk
                                    .get("color")
                                    .and_then(Value::as_str)
                                    .unwrap_or("#2563eb");
                                return (color.to_owned(), "#111827".to_owned());
                            }
                        }
                    }
                }
            }
            ("#9ca3af".to_owned(), "#111827".to_owned())
        }
        _ => ("#2563eb".to_owned(), "#1e3a8a".to_owned()),
    }
}

/// Python `float(value)` for JSON scalars: bools are 0/1, strings are trimmed.
fn py_float(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_print_map(
    title: &str,
    paper_size: PaperSize,
    orientation: Orientation,
    dpi: u16,
    output_format: PrintFormat,
    crs_code: i32,
    attribution: &str,
    show_north_arrow: bool,
    show_scale_bar: bool,
    show_legend: bool,
    extent: &BTreeMap<String, f64>,
    fixed_scale: Option<u32>,
    layers_payload: &[PrintLayerSnapshot],
) -> Result<RenderedMap, AppError> {
    let bytes = match output_format {
        PrintFormat::Png => {
            let (canvas, frame) = render_print_page(
                |frame| Canvas::new(frame.width, frame.height, [255, 255, 255]),
                title,
                paper_size,
                orientation,
                dpi,
                crs_code,
                attribution,
                show_north_arrow,
                show_scale_bar,
                show_legend,
                extent,
                fixed_scale,
                layers_payload,
            )?;
            encode_png(frame.width, frame.height, dpi, &canvas.rgb)
        }
        PrintFormat::Pdf => {
            let (width, height) = paper_dimensions_px(paper_size, orientation, dpi)?;
            let mut book = PdfBook::new(width, height, dpi, 1, "PRINT_OUTPUT_LIMIT");
            add_print_page(
                &mut book,
                title,
                paper_size,
                orientation,
                dpi,
                crs_code,
                attribution,
                show_north_arrow,
                show_scale_bar,
                show_legend,
                extent,
                fixed_scale,
                layers_payload,
            )?;
            book.finish(title)?
        }
    };
    Ok(RenderedMap { bytes })
}

/// Adds one print page as vector PDF. A page too dense for its share of the output limit is
/// drawn raster instead, as every print PDF was before SPEC 093, so dense exports keep working.
#[allow(clippy::too_many_arguments)]
fn add_print_page(
    book: &mut PdfBook,
    title: &str,
    paper_size: PaperSize,
    orientation: Orientation,
    dpi: u16,
    crs_code: i32,
    attribution: &str,
    show_north_arrow: bool,
    show_scale_bar: bool,
    show_legend: bool,
    extent: &BTreeMap<String, f64>,
    fixed_scale: Option<u32>,
    layers_payload: &[PrintLayerSnapshot],
) -> Result<(), AppError> {
    let (page, _) = render_print_page(
        |_| book.page(),
        title,
        paper_size,
        orientation,
        dpi,
        crs_code,
        attribution,
        show_north_arrow,
        show_scale_bar,
        show_legend,
        extent,
        fixed_scale,
        layers_payload,
    )?;
    if !page.overflowed() {
        return book.add(page);
    }
    drop(page);
    let (canvas, _) = render_print_page(
        |frame| Canvas::new(frame.width, frame.height, [255, 255, 255]),
        title,
        paper_size,
        orientation,
        dpi,
        crs_code,
        attribution,
        show_north_arrow,
        show_scale_bar,
        show_legend,
        extent,
        fixed_scale,
        layers_payload,
    )?;
    book.add_raster(&canvas.rgb)
}

/// Draws one print page on the surface built by `new_surface` (raster canvas or vector PDF page).
#[allow(clippy::too_many_arguments)]
fn render_print_page<S: Surface>(
    new_surface: impl FnOnce(&PrintFrameMetrics) -> S,
    title: &str,
    paper_size: PaperSize,
    orientation: Orientation,
    dpi: u16,
    crs_code: i32,
    attribution: &str,
    show_north_arrow: bool,
    show_scale_bar: bool,
    show_legend: bool,
    extent: &BTreeMap<String, f64>,
    fixed_scale: Option<u32>,
    layers_payload: &[PrintLayerSnapshot],
) -> Result<(S, PrintFrameMetrics), AppError> {
    let frame = describe_print_frame(
        paper_size,
        orientation,
        dpi,
        crs_code,
        show_legend,
        extent,
        fixed_scale,
    )?;

    let mut legend_entries: Vec<(String, String, String, LayerSymbol)> = Vec::new();
    for layer in layers_payload {
        let symbol = LayerSymbol::from_style(layer.style.as_ref());
        if let Some(items) = layer
            .style
            .as_ref()
            .and_then(|s| s.get("legend_items"))
            .and_then(Value::as_array)
            .filter(|items| !items.is_empty())
        {
            for li in items {
                let label = li.get("label").and_then(Value::as_str).unwrap_or("");
                let fill = li
                    .get("fill_color")
                    .and_then(Value::as_str)
                    .unwrap_or("#2563eb");
                let stroke = li
                    .get("stroke_color")
                    .and_then(Value::as_str)
                    .unwrap_or("#1e3a8a");
                legend_entries.push((
                    format!("{}: {label}", layer.name),
                    fill.to_owned(),
                    stroke.to_owned(),
                    symbol,
                ));
            }
        } else {
            legend_entries.push((
                layer.name.clone(),
                "#2563eb".to_owned(),
                "#1e3a8a".to_owned(),
                symbol,
            ));
        }
    }

    if show_legend {
        let lx0 = frame.map_x1 + frame.margin / 2;
        let cy = frame.map_y0 + 40;
        if legend_entries.len() > 20 || cy + 26 * (legend_entries.len() as i32) > frame.map_y1 {
            return Err(AppError::validation(
                "PRINT_LEGEND_OVERFLOW",
                "legend does not fit this page",
            ));
        }
        let max_label_x = frame.width as i32 - frame.margin - 8;
        for (label, _, _, _) in &legend_entries {
            if lx0 + 38 + text_width(label) > max_label_x {
                return Err(AppError::validation(
                    "PRINT_LEGEND_OVERFLOW",
                    "legend label does not fit",
                ));
            }
        }
    }

    let mut canvas = new_surface(&frame);
    let w_i = frame.width as i32;
    let h_i = frame.height as i32;
    let margin = frame.margin;

    // Outer border & header
    canvas.stroke_rect(
        margin / 2,
        margin / 2,
        w_i - margin / 2,
        h_i - margin / 2,
        [30, 41, 59],
        3,
    );
    canvas.draw_text(frame.map_x0, margin, title, [15, 23, 42]);
    let subtitle = format!(
        "CRS: EPSG:{crs_code}  |  Paper: {} {}  |  {dpi} DPI",
        paper_size.wire(),
        orientation.wire()
    );
    canvas.draw_text(frame.map_x0, margin + 24, &subtitle, [71, 85, 105]);

    // Map frame background
    canvas.fill_rect(
        frame.map_x0,
        frame.map_y0,
        frame.map_x1,
        frame.map_y1,
        [248, 250, 252],
        255,
    );
    canvas.stroke_rect(
        frame.map_x0,
        frame.map_y0,
        frame.map_x1,
        frame.map_y1,
        [51, 65, 85],
        2,
    );

    // Subtle graticule grid
    for i in 1..4 {
        let gx = frame.map_x0 + (frame.map_w * i) / 4;
        let gy = frame.map_y0 + (frame.map_h * i) / 4;
        canvas.draw_line(
            gx as f64,
            frame.map_y0 as f64,
            gx as f64,
            frame.map_y1 as f64,
            [226, 232, 240],
            1,
            None,
        );
        canvas.draw_line(
            frame.map_x0 as f64,
            gy as f64,
            frame.map_x1 as f64,
            gy as f64,
            [226, 232, 240],
            1,
            None,
        );
    }

    let clip = [frame.map_x0, frame.map_y0, frame.map_x1, frame.map_y1];
    let to_px = |x: f64, y: f64| -> (f64, f64) {
        let px = f64::from(frame.map_x0) + frame.pad_x + (x - frame.min_x) * frame.scale_px;
        let py = f64::from(frame.map_y1) - frame.pad_y - (y - frame.min_y) * frame.scale_px;
        (px, py)
    };

    for layer in layers_payload {
        let style = layer.style.as_ref();
        let symbol = LayerSymbol::from_style(style);
        canvas.set_blend(symbol.blend);
        for feat in &layer.features {
            paint_feature(
                &mut canvas,
                style,
                &symbol,
                &feat.geometry,
                &feat.attributes,
                frame.width,
                clip,
                &to_px,
            )?;
        }
    }
    canvas.set_blend(Blend::Normal);

    // Re-draw map frame border so clipped strokes sit cleanly inside.
    canvas.stroke_rect(
        frame.map_x0,
        frame.map_y0,
        frame.map_x1,
        frame.map_y1,
        [51, 65, 85],
        2,
    );

    if show_north_arrow {
        let nx = frame.map_x1 - 36;
        let ny = frame.map_y0 + 54;
        let arrow = [
            (f64::from(nx), f64::from(ny - 28)),
            (f64::from(nx - 12), f64::from(ny + 8)),
            (f64::from(nx), f64::from(ny)),
            (f64::from(nx + 12), f64::from(ny + 8)),
        ];
        canvas.fill_polygon(&[&arrow], [15, 23, 42], 255, None);
        canvas.draw_text(nx - 12, ny - 44, "N (grid)", [15, 23, 42]);
    }

    if show_scale_bar {
        let bar_px = 80.max(frame.map_w / 5);
        let bar_ground_m = (f64::from(bar_px) / f64::from(frame.map_w)) * frame.ground_width_m;
        let label_txt = if bar_ground_m >= 1000.0 {
            format!("{:.2} km", bar_ground_m / 1000.0)
        } else {
            format!("{bar_ground_m:.0} m")
        };
        let bx0 = frame.map_x0 + 20;
        let by0 = frame.map_y1 - 28;
        canvas.fill_rect(bx0, by0, bx0 + bar_px, by0 + 10, [15, 23, 42], 255);
        canvas.fill_rect(
            bx0 + bar_px / 2,
            by0,
            bx0 + bar_px,
            by0 + 10,
            [255, 255, 255],
            255,
        );
        canvas.stroke_rect(bx0, by0, bx0 + bar_px, by0 + 10, [15, 23, 42], 1);
        let scale_label = format!(
            "Scale 1:{} ({label_txt})",
            format_with_commas(frame.scale_denominator)
        );
        canvas.draw_text(bx0, by0 - 18, &scale_label, [15, 23, 42]);
    }

    if show_legend {
        let lx0 = frame.map_x1 + margin / 2;
        let ly0 = frame.map_y0;
        canvas.fill_rect(lx0, ly0, w_i - margin, frame.map_y1, [255, 255, 255], 255);
        canvas.stroke_rect(lx0, ly0, w_i - margin, frame.map_y1, [148, 163, 184], 2);
        canvas.draw_text(lx0 + 12, ly0 + 12, "LEGEND", [15, 23, 42]);
        let mut cy = ly0 + 40;
        for (label, fhex, shex, symbol) in &legend_entries {
            legend_swatch(
                &mut canvas,
                [lx0 + 12, cy, lx0 + 30, cy + 16],
                hex_to_rgb(fhex),
                hex_to_rgb(shex),
                symbol,
            );
            canvas.draw_text(lx0 + 38, cy + 1, label, [30, 41, 59]);
            cy += 26;
        }
    }

    let attr_line = format!("Attribution: {attribution}");
    canvas.draw_text(frame.map_x0, frame.map_y1 + 14, &attr_line, [51, 65, 85]);
    canvas.draw_text(
        frame.map_x0,
        frame.map_y1 + 36,
        &frame.scale_accuracy_note,
        [100, 116, 139],
    );

    Ok((canvas, frame))
}

/// Legend key: the layer's marker, or its fill (solid, hatched or hollow) with a solid or dashed
/// outline. A plain layer draws the original filled box.
fn legend_swatch<S: Surface>(
    canvas: &mut S,
    [x0, y0, x1, y1]: [i32; 4],
    fill: [u8; 3],
    stroke: [u8; 3],
    symbol: &LayerSymbol,
) {
    if let Some(parts) = symbol.marker {
        let center = (f64::from(x0 + x1) / 2.0, f64::from(y0 + y1) / 2.0);
        draw_marker(canvas, parts, center, f64::from(y1 - y0 + 2), fill, None);
        return;
    }
    let (a, b, c, d) = (f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1));
    let ring = [(a, b), (c, b), (c, d), (a, d), (a, b)];
    match symbol.pattern {
        None => canvas.fill_rect(x0, y0, x1, y1, fill, 220),
        Some("none") => {}
        Some(pattern) => hatch_polygon(canvas, &[&ring[..]], pattern, fill, 4.0, [x0, y0, x1, y1]),
    }
    if symbol.dash.is_empty() {
        canvas.stroke_rect(x0, y0, x1, y1, stroke, 1);
    } else {
        canvas.stroke_polyline(&ring, stroke, 1, symbol.dash, None);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_atlas_pdf(
    title: &str,
    paper_size: PaperSize,
    orientation: Orientation,
    dpi: u16,
    crs_code: i32,
    attribution: &str,
    show_north_arrow: bool,
    show_scale_bar: bool,
    show_legend: bool,
    fixed_scale: Option<u32>,
    pages: &[(String, BTreeMap<String, f64>)],
    layers: &[PrintLayerSnapshot],
) -> Result<RenderedMap, AppError> {
    let (width, height) = paper_dimensions_px(paper_size, orientation, dpi)?;
    if pages.is_empty() || pages.len() > ATLAS_MAX_PAGES {
        return Err(AppError::validation(
            "ATLAS_LIMIT",
            "Atlas page budget exceeded",
        ));
    }
    // Pages are written as they are drawn; the book enforces the output size limit.
    let mut book = PdfBook::new(width, height, dpi, pages.len(), "ATLAS_LIMIT");
    for (index, (fid, extent)) in pages.iter().enumerate() {
        let page_title = format!(
            "{} | {}/{} | {}",
            title.chars().take(80).collect::<String>(),
            index + 1,
            pages.len(),
            fid.chars().take(60).collect::<String>()
        );
        add_print_page(
            &mut book,
            &page_title,
            paper_size,
            orientation,
            dpi,
            crs_code,
            attribution,
            show_north_arrow,
            show_scale_bar,
            show_legend,
            extent,
            fixed_scale,
            layers,
        )?;
    }
    Ok(RenderedMap {
        bytes: book.finish(title)?,
    })
}

/// Paint one feature with its layer style, symbol and the style's label (print and WMS share this).
#[allow(clippy::too_many_arguments)]
fn paint_feature<S: Surface>(
    canvas: &mut S,
    style: Option<&Value>,
    symbol: &LayerSymbol,
    geometry: &Value,
    attributes: &Value,
    page_width: u32,
    clip: [i32; 4],
    to_px: &dyn Fn(f64, f64) -> (f64, f64),
) -> Result<(), AppError> {
    let (Some(kind), Some(coords)) = (
        geometry.get("type").and_then(Value::as_str),
        geometry.get("coordinates"),
    ) else {
        return Ok(());
    };
    let (fill_hex, stroke_hex) = resolve_feature_color(style, attributes);
    let anchor = paint_geometry(
        canvas,
        kind,
        coords,
        hex_to_rgb(&fill_hex),
        hex_to_rgb(&stroke_hex),
        symbol,
        page_width,
        clip,
        to_px,
    )?;
    let label_field = style
        .and_then(|s| s.get("label_field"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    if let (Some(field), Some((ax, ay))) = (label_field, anchor) {
        if let Some(value) = attributes.get(field).filter(|v| !v.is_null()) {
            canvas.draw_text_clipped(
                ax.round() as i32,
                ay.round() as i32,
                &pythonish_str(value),
                [15, 23, 42],
                Some(clip),
            );
        }
    }
    Ok(())
}

/// SPEC 090 WMS GetMap: `layers` are `(style, feature rows)` already in the map CRS, painted
/// bottom-up into `bbox` (x/y). A transparent map keys its white background out.
pub(crate) fn render_wms_png(
    width: u32,
    height: u32,
    bbox: [f64; 4],
    layers: &[(Option<Value>, Vec<Value>)],
    transparent: bool,
) -> Result<Vec<u8>, AppError> {
    let mut canvas = Canvas::new(width, height, [255, 255, 255]);
    let clip = [0, 0, width as i32 - 1, height as i32 - 1];
    let (sx, sy) = (
        f64::from(width) / (bbox[2] - bbox[0]),
        f64::from(height) / (bbox[3] - bbox[1]),
    );
    let to_px = |x: f64, y: f64| ((x - bbox[0]) * sx, (bbox[3] - y) * sy);
    for (style, features) in layers {
        // Blend modes stay Normal: screen/lighten over the white key would erase a transparent map.
        let symbol = LayerSymbol::from_style(style.as_ref());
        for feature in features {
            paint_feature(
                &mut canvas,
                style.as_ref(),
                &symbol,
                &feature["geometry"],
                &feature["attributes"],
                width,
                clip,
                &to_px,
            )?;
        }
    }
    let key = transparent.then_some([255, 255, 255]);
    Ok(encode_png_keyed(width, height, 72, &canvas.rgb, key))
}

#[allow(clippy::too_many_arguments)]
fn paint_geometry<S: Surface>(
    canvas: &mut S,
    kind: &str,
    coords: &Value,
    fill_rgb: [u8; 3],
    stroke_rgb: [u8; 3],
    symbol: &LayerSymbol,
    page_width: u32,
    clip: [i32; 4],
    to_px: &dyn Fn(f64, f64) -> (f64, f64),
) -> Result<Option<(f64, f64)>, AppError> {
    match kind {
        "Point" => {
            let Some((x, y)) = coord_pair(coords) else {
                return Ok(None);
            };
            let (px, py) = to_px(x, y);
            let r = 4.max(page_width as i32 / 240);
            if let Some(parts) = symbol.marker {
                draw_marker(
                    canvas,
                    parts,
                    (px, py),
                    f64::from(3 * r),
                    fill_rgb,
                    Some(clip),
                );
            } else {
                canvas.fill_circle(px, py, r, fill_rgb, 180, Some(clip));
                canvas.stroke_circle(px, py, r, stroke_rgb, 2, Some(clip));
            }
            Ok(Some((px + f64::from(r) + 4.0, py - f64::from(r))))
        }
        "LineString" => {
            let pts = coord_seq(coords, to_px);
            if pts.len() < 2 {
                return Ok(None);
            }
            let width = 2.max(page_width as i32 / 400);
            canvas.stroke_polyline(&pts, stroke_rgb, width, symbol.dash, Some(clip));
            Ok(Some(pts[pts.len() / 2]))
        }
        "Polygon" => {
            let Some(ring_vals) = coords.as_array() else {
                return Ok(None);
            };
            let rings: Vec<Vec<(f64, f64)>> = ring_vals
                .iter()
                .map(|r| coord_seq(r, to_px))
                .filter(|r| !r.is_empty())
                .collect();
            if rings.is_empty() {
                return Ok(None);
            }
            let ring_refs: Vec<&[(f64, f64)]> = rings.iter().map(Vec::as_slice).collect();
            match symbol.pattern {
                None => canvas.fill_polygon(&ring_refs, fill_rgb, 180, Some(clip)),
                Some("none") => {}
                Some(pattern) => {
                    let spacing = (f64::from(page_width) / 220.0).max(6.0);
                    hatch_polygon(canvas, &ring_refs, pattern, fill_rgb, spacing, clip);
                }
            }
            for ring in &rings {
                canvas.stroke_polyline(ring, stroke_rgb, 1, symbol.dash, Some(clip));
            }
            let outer = &rings[0];
            let n = outer.len() as f64;
            let cx = outer.iter().map(|p| p.0).sum::<f64>() / n;
            let cy = outer.iter().map(|p| p.1).sum::<f64>() / n;
            Ok(Some((cx, cy)))
        }
        "MultiPoint" | "MultiLineString" | "MultiPolygon" => {
            let sub = &kind[5..];
            let Some(members) = coords.as_array() else {
                return Ok(None);
            };
            let mut first = None;
            for member in members {
                let anchor = paint_geometry(
                    canvas, sub, member, fill_rgb, stroke_rgb, symbol, page_width, clip, to_px,
                )?;
                if first.is_none() {
                    first = anchor;
                }
            }
            Ok(first)
        }
        other => Err(AppError::validation(
            "UNSUPPORTED_PRINT_GEOMETRY",
            format!("unsupported print geometry {other:?}"),
        )),
    }
}

fn coord_pair(value: &Value) -> Option<(f64, f64)> {
    let arr = value.as_array()?;
    let x = arr.first()?.as_f64()?;
    let y = arr.get(1)?.as_f64()?;
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

fn coord_seq(value: &Value, to_px: &dyn Fn(f64, f64) -> (f64, f64)) -> Vec<(f64, f64)> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(coord_pair)
                .map(|(x, y)| to_px(x, y))
                .collect()
        })
        .unwrap_or_default()
}

// ----- Drawing surfaces -----

/// Page drawing in pixel coordinates at the export DPI. `Canvas` rasterises the calls (PNG);
/// the PDF page records them as vector operators. Symbol helpers have raster defaults built
/// from the primitives; the PDF page overrides them with native paths and dashes.
pub(crate) trait Surface {
    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], alpha: u8);
    fn stroke_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], width: i32);
    fn fill_circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: i32,
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    );
    fn stroke_circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: i32,
        color: [u8; 3],
        width: i32,
        clip: Option<[i32; 4]>,
    );
    #[allow(clippy::too_many_arguments)]
    fn draw_line(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: [u8; 3],
        width: i32,
        clip: Option<[i32; 4]>,
    );
    fn fill_polygon(
        &mut self,
        rings: &[&[(f64, f64)]],
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    );
    fn draw_text_at_size(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: [u8; 3],
        size: f32,
        clip: Option<[i32; 4]>,
    );
    /// Blend mode for everything drawn until the next call.
    fn set_blend(&mut self, blend: Blend);

    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: [u8; 3]) {
        self.draw_text_at_size(x, y, text, color, TEXT_EM_PX, None);
    }

    fn draw_text_clipped(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: [u8; 3],
        clip: Option<[i32; 4]>,
    ) {
        self.draw_text_at_size(x, y, text, color, TEXT_EM_PX, clip);
    }

    /// Open polyline; `dash` is in line widths. Without a dash this is the original per-segment stroke.
    fn stroke_polyline(
        &mut self,
        pts: &[(f64, f64)],
        color: [u8; 3],
        width: i32,
        dash: &[f64],
        clip: Option<[i32; 4]>,
    ) {
        for [a, b] in dash_segments(pts, dash, f64::from(width), clip) {
            self.draw_line(a.0, a.1, b.0, b.1, color, width, clip);
        }
    }

    fn fill_path(&mut self, path: &[PathOp], color: [u8; 3], clip: Option<[i32; 4]>) {
        let rings = flatten(path);
        let refs: Vec<&[(f64, f64)]> = rings.iter().map(Vec::as_slice).collect();
        self.fill_polygon(&refs, color, 255, clip);
    }

    fn stroke_path(&mut self, path: &[PathOp], color: [u8; 3], width: f64, clip: Option<[i32; 4]>) {
        let width = (width.round() as i32).max(1);
        for line in flatten(path) {
            self.stroke_polyline(&line, color, width, &[], clip);
        }
    }
}

impl Surface for Canvas {
    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], alpha: u8) {
        Canvas::fill_rect(self, x0, y0, x1, y1, color, alpha);
    }

    fn stroke_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], width: i32) {
        Canvas::stroke_rect(self, x0, y0, x1, y1, color, width);
    }

    fn fill_circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: i32,
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    ) {
        Canvas::fill_circle(self, cx, cy, radius, color, alpha, clip);
    }

    fn stroke_circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: i32,
        color: [u8; 3],
        width: i32,
        clip: Option<[i32; 4]>,
    ) {
        Canvas::stroke_circle(self, cx, cy, radius, color, width, clip);
    }

    fn draw_line(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: [u8; 3],
        width: i32,
        clip: Option<[i32; 4]>,
    ) {
        Canvas::draw_line(self, x0, y0, x1, y1, color, width, clip);
    }

    fn fill_polygon(
        &mut self,
        rings: &[&[(f64, f64)]],
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    ) {
        Canvas::fill_polygon(self, rings, color, alpha, clip);
    }

    fn draw_text_at_size(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: [u8; 3],
        size: f32,
        clip: Option<[i32; 4]>,
    ) {
        Canvas::draw_text_at_size(self, x, y, text, color, size, clip);
    }

    fn set_blend(&mut self, blend: Blend) {
        self.blend = blend;
    }
}

// ----- Pure-Rust RGB Canvas & Primitives -----

pub(crate) struct Canvas {
    width: usize,
    height: usize,
    pub(crate) rgb: Vec<u8>,
    blend: Blend,
}

impl Canvas {
    pub(crate) fn new(width: u32, height: u32, bg: [u8; 3]) -> Self {
        let w = width as usize;
        let h = height as usize;
        let mut rgb = Vec::with_capacity(w * h * 3);
        for _ in 0..(w * h) {
            rgb.extend_from_slice(&bg);
        }
        Self {
            width: w,
            height: h,
            rgb,
            blend: Blend::Normal,
        }
    }

    fn blend_pixel(&mut self, x: i32, y: i32, color: [u8; 3], alpha: u8, clip: Option<[i32; 4]>) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        if let Some([cx0, cy0, cx1, cy1]) = clip {
            if x < cx0 || y < cy0 || x > cx1 || y > cy1 {
                return;
            }
        }
        let idx = (y as usize * self.width + x as usize) * 3;
        let color = self
            .blend
            .apply([self.rgb[idx], self.rgb[idx + 1], self.rgb[idx + 2]], color);
        if alpha == 255 {
            self.rgb[idx] = color[0];
            self.rgb[idx + 1] = color[1];
            self.rgb[idx + 2] = color[2];
        } else if alpha > 0 {
            let a = u16::from(alpha);
            let inv = 255 - a;
            self.rgb[idx] =
                ((u16::from(color[0]) * a + u16::from(self.rgb[idx]) * inv) / 255) as u8;
            self.rgb[idx + 1] =
                ((u16::from(color[1]) * a + u16::from(self.rgb[idx + 1]) * inv) / 255) as u8;
            self.rgb[idx + 2] =
                ((u16::from(color[2]) * a + u16::from(self.rgb[idx + 2]) * inv) / 255) as u8;
        }
    }

    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], alpha: u8) {
        let rx0 = x0.max(0);
        let ry0 = y0.max(0);
        let rx1 = x1.min(self.width as i32 - 1);
        let ry1 = y1.min(self.height as i32 - 1);
        for y in ry0..=ry1 {
            for x in rx0..=rx1 {
                self.blend_pixel(x, y, color, alpha, None);
            }
        }
    }

    fn stroke_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], width: i32) {
        for offset in 0..width {
            let lx0 = x0 + offset;
            let ly0 = y0 + offset;
            let lx1 = x1 - offset;
            let ly1 = y1 - offset;
            if lx0 > lx1 || ly0 > ly1 {
                break;
            }
            for x in lx0..=lx1 {
                self.blend_pixel(x, ly0, color, 255, None);
                self.blend_pixel(x, ly1, color, 255, None);
            }
            for y in ly0..=ly1 {
                self.blend_pixel(lx0, y, color, 255, None);
                self.blend_pixel(lx1, y, color, 255, None);
            }
        }
    }

    fn fill_circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: i32,
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    ) {
        let r2 = f64::from(radius * radius);
        let ix = cx.round() as i32;
        let iy = cy.round() as i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if f64::from(dx * dx + dy * dy) <= r2 {
                    self.blend_pixel(ix + dx, iy + dy, color, alpha, clip);
                }
            }
        }
    }

    pub(crate) fn stroke_circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: i32,
        color: [u8; 3],
        width: i32,
        clip: Option<[i32; 4]>,
    ) {
        let outer2 = f64::from(radius * radius);
        let inner = (radius - width).max(0);
        let inner2 = f64::from(inner * inner);
        let ix = cx.round() as i32;
        let iy = cy.round() as i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let d2 = f64::from(dx * dx + dy * dy);
                if d2 <= outer2 && d2 >= inner2 {
                    self.blend_pixel(ix + dx, iy + dy, color, 255, clip);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_line(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: [u8; 3],
        width: i32,
        clip: Option<[i32; 4]>,
    ) {
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return;
        }
        let half = (width - 1).max(0) / 2;
        let extra = width - 1 - half;
        // Clip to the visible rect (plus stroke width) so step count is bounded without gaps.
        let [rx0, ry0, rx1, ry1] =
            clip.unwrap_or([0, 0, self.width as i32 - 1, self.height as i32 - 1]);
        let rect = [
            f64::from(rx0 - width),
            f64::from(ry0 - width),
            f64::from(rx1 + width),
            f64::from(ry1 + width),
        ];
        let Some((x0, y0, x1, y1)) = clip_segment(x0, y0, x1, y1, rect) else {
            return;
        };
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).ceil() as i32;
        if steps == 0 {
            let ix = x0.round() as i32;
            let iy = y0.round() as i32;
            for oy in -half..=extra {
                for ox in -half..=extra {
                    self.blend_pixel(ix + ox, iy + oy, color, 255, clip);
                }
            }
            return;
        }
        for i in 0..=steps {
            let t = f64::from(i) / f64::from(steps);
            let ix = (x0 + dx * t).round() as i32;
            let iy = (y0 + dy * t).round() as i32;
            for oy in -half..=extra {
                for ox in -half..=extra {
                    self.blend_pixel(ix + ox, iy + oy, color, 255, clip);
                }
            }
        }
    }

    fn fill_polygon(
        &mut self,
        rings: &[&[(f64, f64)]],
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    ) {
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for ring in rings {
            for &(_, y) in *ring {
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        if !min_y.is_finite() || !max_y.is_finite() {
            return;
        }
        let (cy0, cy1) = match clip {
            Some([_, y0, _, y1]) => (y0.max(0), y1.min(self.height as i32 - 1)),
            None => (0, self.height as i32 - 1),
        };
        let start_y = (min_y.floor() as i32).max(cy0);
        let end_y = (max_y.ceil() as i32).min(cy1);
        let mut intersections = Vec::new();
        for y in start_y..=end_y {
            intersections.clear();
            let fy = f64::from(y) + 0.5;
            for ring in rings {
                if ring.len() < 2 {
                    continue;
                }
                for idx in 0..ring.len() {
                    let (ax, ay) = ring[idx];
                    let (bx, by) = ring[(idx + 1) % ring.len()];
                    if (ay <= fy && by > fy) || (by <= fy && ay > fy) {
                        let x = ax + (fy - ay) * (bx - ax) / (by - ay);
                        if x.is_finite() {
                            intersections.push(x);
                        }
                    }
                }
            }
            intersections.sort_by(f64::total_cmp);
            for pair in intersections.chunks_exact(2) {
                let mut x_start = pair[0].ceil() as i32;
                let mut x_end = pair[1].floor() as i32;
                if let Some([cx0, _, cx1, _]) = clip {
                    x_start = x_start.max(cx0);
                    x_end = x_end.min(cx1);
                } else {
                    x_start = x_start.max(0);
                    x_end = x_end.min(self.width as i32 - 1);
                }
                for x in x_start..=x_end {
                    self.blend_pixel(x, y, color, alpha, clip);
                }
            }
        }
    }

    pub(crate) fn draw_text_at_size(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: [u8; 3],
        size: f32,
        clip: Option<[i32; 4]>,
    ) {
        let font = noto_sans();
        let metrics = font.linear_glyph_metrics();
        // Text ignores the layer blend so labels stay legible (screen/lighten would wash them out).
        let blend = std::mem::replace(&mut self.blend, Blend::Normal);
        layout_text(
            font,
            text,
            x as f32,
            y as f32,
            size,
            |glyph, x, y, scale| {
                let (Some(bounds), Some(outline)) = (metrics.extents(glyph), font.outline(glyph))
                else {
                    return;
                };
                // Round local bounds before adding the whole-pixel origin.
                let left = (bounds.x_bearing * scale + x.fract()).floor() + x.trunc();
                let right =
                    ((bounds.x_bearing + bounds.width) * scale + x.fract()).ceil() + x.trunc();
                let top = (bounds.y_bearing * -scale + y.fract()).floor() + y.trunc();
                let bottom =
                    ((bounds.y_bearing - bounds.height) * -scale + y.fract()).ceil() + y.trunc();
                if right <= left || bottom <= top {
                    return;
                }
                let mut raster = Rasterizer::new((right - left) as usize, (bottom - top) as usize);
                let mut pen = GlyphRasterizer {
                    raster: &mut raster,
                    scale,
                    offset: point(x - left, y - top),
                    current: point(0.0, 0.0),
                    start: point(0.0, 0.0),
                };
                if outline.draw(DrawMemory::Scratch, &mut pen).is_err() {
                    return;
                }
                raster.for_each_pixel_2d(|gx, gy, coverage| {
                    let alpha = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
                    self.blend_pixel(
                        left as i32 + gx as i32,
                        top as i32 + gy as i32,
                        color,
                        alpha,
                        clip,
                    );
                });
            },
        );
        self.blend = blend;
    }
}

/// Liang-Barsky: the part of segment (x0,y0)-(x1,y1) inside `[min_x, min_y, max_x, max_y]`.
pub(crate) fn clip_segment(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    rect: [f64; 4],
) -> Option<(f64, f64, f64, f64)> {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, x0 - rect[0]),
        (dx, rect[2] - x0),
        (-dy, y0 - rect[1]),
        (dy, rect[3] - y0),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((x0 + t0 * dx, y0 + t0 * dy, x0 + t1 * dx, y0 + t1 * dy))
}

// Noto Sans Regular (SIL OFL 1.1, see assets/fonts/OFL.txt): covers Vietnamese.
pub(crate) const NOTO_SANS_BYTES: &[u8] = include_bytes!("../../assets/fonts/NotoSans-Regular.ttf");
/// Pillow's default `ImageDraw.text` font is a 10 px em FreeType font.
const TEXT_EM_PX: f32 = 10.0;

pub(crate) fn noto_sans() -> &'static ScalerFont {
    static FONT: OnceLock<ScalerFont> = OnceLock::new();
    FONT.get_or_init(|| {
        let font = Font::new(NOTO_SANS_BYTES, 0).expect("bundled Noto Sans parses");
        ScalerFont::force_unhinted(font, None)
    })
}

/// Lays out `text` with its top (ascender) at `y`, like Pillow's default "la" anchor.
/// Visits positioned glyphs and returns the final caret x.
pub(crate) fn layout_text(
    font: &ScalerFont,
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    mut glyph_at: impl FnMut(GlyphId, f32, f32, f32),
) -> f32 {
    let metrics = font.metrics();
    let line = metrics
        .h_line()
        .expect("bundled Noto Sans has line metrics");
    let height = line.ascender - line.descender;
    let scale = (size * height / f32::from(metrics.units_per_em())) / height;
    let baseline = y + scale * line.ascender;
    let map = font.font().charmap();
    let glyph_metrics = font.linear_glyph_metrics();
    let mut caret = x;
    // The bundled Noto Sans has no legacy `kern` table. Keep its nominal advances.
    for ch in text.chars().filter(|c| !c.is_control()) {
        let id = map.map_unicode(ch).unwrap_or(GlyphId::NOTDEF);
        glyph_at(id, caret, baseline, scale);
        caret += scale * glyph_metrics.h_advance(id);
    }
    caret
}

fn text_width(text: &str) -> i32 {
    layout_text(noto_sans(), text, 0.0, 0.0, TEXT_EM_PX, |_, _, _, _| {}).ceil() as i32
}

struct GlyphRasterizer<'a> {
    raster: &'a mut Rasterizer,
    scale: f32,
    offset: Point,
    current: Point,
    start: Point,
}

impl GlyphRasterizer<'_> {
    fn pixel(&self, x: f32, y: f32) -> Point {
        point(
            x * self.scale + self.offset.x,
            y * -self.scale + self.offset.y,
        )
    }
}

impl PathSink for GlyphRasterizer<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.current = self.pixel(x, y);
        self.start = self.current;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let next = self.pixel(x, y);
        self.raster.draw_line(self.current, next);
        self.current = next;
    }

    fn quad_to(&mut self, x0: f32, y0: f32, x: f32, y: f32) {
        let next = self.pixel(x, y);
        self.raster
            .draw_quad(self.current, self.pixel(x0, y0), next);
        self.current = next;
    }

    fn curve_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, x: f32, y: f32) {
        let next = self.pixel(x, y);
        self.raster
            .draw_cubic(self.current, self.pixel(x0, y0), self.pixel(x1, y1), next);
        self.current = next;
    }

    fn close(&mut self) {
        self.raster.draw_line(self.current, self.start);
        self.current = self.start;
    }
}

// ----- PNG and PDF encoders -----

/// RFC 1950 zlib stream (DEFLATE + Adler-32); level 6 is zlib's and Pillow's default.
pub(crate) fn zlib(raw: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(raw, 6)
}

pub(crate) fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = crc32fast::hash(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

pub(crate) fn encode_png(width: u32, height: u32, dpi: u16, rgb: &[u8]) -> Vec<u8> {
    encode_png_keyed(width, height, dpi, rgb, None)
}

/// RGB PNG; `key` adds a tRNS chunk that makes that one color fully transparent.
pub(crate) fn encode_png_keyed(
    width: u32,
    height: u32,
    dpi: u16,
    rgb: &[u8],
    key: Option<[u8; 3]>,
) -> Vec<u8> {
    let row_bytes = width as usize * 3;
    let mut scanlines = Vec::with_capacity((row_bytes + 1) * height as usize);
    for row in rgb.chunks_exact(row_bytes) {
        scanlines.push(0_u8);
        scanlines.extend_from_slice(row);
    }
    let idat = zlib(&scanlines);

    let mut out = Vec::with_capacity(128 + idat.len());
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0_u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // RGB
    push_png_chunk(&mut out, b"IHDR", &ihdr);

    let ppm = ((f64::from(dpi) / 0.0254).round()) as u32;
    let mut phys = [0_u8; 9];
    phys[0..4].copy_from_slice(&ppm.to_be_bytes());
    phys[4..8].copy_from_slice(&ppm.to_be_bytes());
    phys[8] = 1; // meter
    push_png_chunk(&mut out, b"pHYs", &phys);
    if let Some([r, g, b]) = key {
        push_png_chunk(&mut out, b"tRNS", &[0, r, 0, g, 0, b]);
    }

    push_png_chunk(&mut out, b"IDAT", &idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovg_storage::cartography::PrintFeatureRow;
    use uuid::Uuid;

    fn render_test(
        features: Vec<PrintFeatureRow>,
        extent: Option<BTreeMap<String, f64>>,
        legend: bool,
        layers: Option<Vec<PrintLayerSnapshot>>,
        output_format: PrintFormat,
    ) -> Result<(RenderedMap, PrintFrameMetrics), AppError> {
        let extent = extent.unwrap_or_else(|| {
            BTreeMap::from([
                ("min_x".to_owned(), 0.0),
                ("min_y".to_owned(), 0.0),
                ("max_x".to_owned(), 100.0),
                ("max_y".to_owned(), 100.0),
            ])
        });
        let layers = layers.unwrap_or_else(|| {
            vec![PrintLayerSnapshot {
                id: Uuid::new_v4(),
                name: "control".to_owned(),
                layer_revision: 1,
                source_id: Uuid::new_v4(),
                content_revision: "a".repeat(64),
                schema_revision: "b".repeat(64),
                source_crs: 5899,
                transformation_operation: None,
                style: None,
                style_id: None,
                style_revision: 0,
                style_fingerprint: None,
                features,
            }]
        });
        let frame = describe_print_frame(
            PaperSize::A4,
            Orientation::Landscape,
            150,
            5899,
            legend,
            &extent,
            None,
        )?;
        let rendered = render_print_map(
            "Synthetic map",
            PaperSize::A4,
            Orientation::Landscape,
            150,
            output_format,
            5899,
            "Synthetic",
            false,
            false,
            legend,
            &extent,
            None,
            &layers,
        )?;
        Ok((rendered, frame))
    }

    fn styled(style: Value, features: Vec<PrintFeatureRow>) -> PrintLayerSnapshot {
        PrintLayerSnapshot {
            id: Uuid::new_v4(),
            name: "Thửa đất".to_owned(),
            layer_revision: 1,
            source_id: Uuid::new_v4(),
            content_revision: "a".repeat(64),
            schema_revision: "b".repeat(64),
            source_crs: 5899,
            transformation_operation: None,
            style: Some(style),
            style_id: None,
            style_revision: 1,
            style_fingerprint: None,
            features,
        }
    }

    fn feature(id: &str, geometry: Value) -> PrintFeatureRow {
        PrintFeatureRow {
            feature_id: id.to_owned(),
            attributes: json!({"name": "Thửa 1"}),
            geometry,
        }
    }

    fn square_extent(size: f64) -> BTreeMap<String, f64> {
        BTreeMap::from([
            ("min_x".to_owned(), 0.0),
            ("min_y".to_owned(), 0.0),
            ("max_x".to_owned(), size),
            ("max_y".to_owned(), size),
        ])
    }

    /// Decompressed bodies of the Flate streams, for asserting content operators.
    fn pdf_streams(pdf: &[u8]) -> String {
        let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
        let (mut out, mut rest) = (String::new(), pdf);
        while let Some(start) = find(rest, b"\nstream\n") {
            let body = &rest[start + 8..];
            let Some(end) = find(body, b"\nendstream") else {
                break;
            };
            if let Ok(raw) = miniz_oxide::inflate::decompress_to_vec_zlib(&body[..end]) {
                out.push_str(&String::from_utf8_lossy(&raw));
            }
            rest = &body[end..];
        }
        out
    }

    #[test]
    fn server_pdf_is_vector_with_embedded_font_and_blend_modes() {
        let layers = || {
            vec![styled(
                json!({"mode": "single", "label_field": "name", "style_spec": {
                    "fill_color": "#cc3300", "stroke_color": "#111827", "marker": "boundary-mark",
                    "fill_pattern": "diagonal-up", "line_dash": "dash", "blend_mode": "multiply"
                }}),
                vec![
                    feature(
                        "p",
                        json!({"type": "Polygon", "coordinates": [[[10, 10], [90, 10], [90, 90], [10, 90], [10, 10]]]}),
                    ),
                    feature(
                        "l",
                        json!({"type": "LineString", "coordinates": [[0, 50], [100, 60]]}),
                    ),
                    feature("m", json!({"type": "Point", "coordinates": [50, 50]})),
                    feature(
                        "far",
                        json!({"type": "Point", "coordinates": [1.0e7, 1.0e7]}),
                    ),
                ],
            )]
        };
        let (pdf, _) = render_test(vec![], None, true, Some(layers()), PrintFormat::Pdf).unwrap();
        let bytes = &pdf.bytes;
        assert!(bytes.starts_with(b"%PDF-1.4\n") && bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains("/Subtype /Image"), "no raster page image");
        for key in [
            "/FontFile2",
            "/Identity-H",
            "/ToUnicode",
            "/CIDFontType2",
            "/BM /Multiply",
        ] {
            assert!(text.contains(key), "missing {key}");
        }
        // ToUnicode keeps Vietnamese labels searchable ("ử" is U+1EED).
        assert!(text.contains("<1EED>"));
        let ops = pdf_streams(bytes);
        for op in [
            " m\n", " l\n", " c\n", " re\n", "\nf\n", "\nS\n", " Tj\n", " gs\n", " d\n", "\nW\n",
            " Tf\n",
        ] {
            assert!(ops.contains(op), "missing operator {op:?}");
        }
        // The far point is outside the frame and adds nothing.
        let unclipped = vec![styled(
            json!({"mode": "single", "style_spec": {"marker": "boundary-mark"}}),
            vec![feature(
                "far",
                json!({"type": "Point", "coordinates": [1.0e7, 1.0e7]}),
            )],
        )];
        let (empty, _) =
            render_test(vec![], None, false, Some(unclipped), PrintFormat::Pdf).unwrap();
        assert!(!pdf_streams(&empty.bytes).contains(" c\n"));

        // The same layers render to PNG through the raster surface.
        let (png, _) = render_test(vec![], None, true, Some(layers()), PrintFormat::Png).unwrap();
        assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn fixed_scale_draws_exactly_that_scale() {
        let extent = BTreeMap::from([
            ("min_x".to_owned(), 500_000.0),
            ("min_y".to_owned(), 1_200_000.0),
            ("max_x".to_owned(), 500_100.0),
            ("max_y".to_owned(), 1_200_080.0),
        ]);
        let frame = describe_print_frame(
            PaperSize::A4,
            Orientation::Landscape,
            150,
            5899,
            true,
            &extent,
            Some(1000),
        )
        .unwrap();
        assert_eq!(frame.scale_denominator, 1000);
        assert!(frame.scale_accuracy_note.contains("1:1,000"));
        let e = |k: &str| frame.effective_extent[k].as_f64().unwrap();
        // One page pixel at 150 DPI is 25.4 mm / 150; at 1:1000 that is 0.1693 m of ground.
        let expected = f64::from(frame.map_w) * 0.0254 / 150.0 * 1000.0;
        assert!((e("max_x") - e("min_x") - expected).abs() < 1e-6);
        assert!(((e("max_x") + e("min_x")) / 2.0 - 500_050.0).abs() < 1e-6);
        assert!(((e("max_y") + e("min_y")) / 2.0 - 1_200_040.0).abs() < 1e-6);

        let geographic = BTreeMap::from([
            ("min_x".to_owned(), 105.80),
            ("min_y".to_owned(), 21.00),
            ("max_x".to_owned(), 105.81),
            ("max_y".to_owned(), 21.01),
        ]);
        let frame = describe_print_frame(
            PaperSize::A3,
            Orientation::Portrait,
            300,
            4326,
            false,
            &geographic,
            Some(5000),
        )
        .unwrap();
        assert_eq!(frame.scale_denominator, 5000);

        // Web Mercator: one CRS metre is cos(latitude) ground metres at the frame centre.
        let lat = 21.0_f64.to_radians();
        let y = 6_378_137.0 * (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln();
        let mercator = BTreeMap::from([
            ("min_x".to_owned(), 11_778_000.0),
            ("min_y".to_owned(), y - 50.0),
            ("max_x".to_owned(), 11_778_100.0),
            ("max_y".to_owned(), y + 50.0),
        ]);
        let frame = describe_print_frame(
            PaperSize::A4,
            Orientation::Landscape,
            150,
            3857,
            false,
            &mercator,
            Some(2000),
        )
        .unwrap();
        assert_eq!(frame.scale_denominator, 2000);
        let e = |k: &str| frame.effective_extent[k].as_f64().unwrap();
        let ground = (e("max_x") - e("min_x")) * lat.cos();
        assert!((ground - f64::from(frame.map_w) * 0.0254 / 150.0 * 2000.0).abs() < 1e-3);

        let fitted = describe_print_frame(
            PaperSize::A4,
            Orientation::Landscape,
            150,
            5899,
            true,
            &extent,
            None,
        )
        .unwrap();
        assert_ne!(fitted.scale_denominator, 1000);
    }

    #[test]
    fn atlas_writes_up_to_500_vector_pages_within_the_output_limit() {
        let extent = square_extent(100.0);
        let layers = vec![styled(
            json!({"mode": "single", "style_spec": {"fill_pattern": "cross"}}),
            vec![feature(
                "p",
                json!({"type": "Polygon", "coordinates": [[[10, 10], [90, 10], [90, 90], [10, 10]]]}),
            )],
        )];
        let atlas = |count: usize| {
            let pages: Vec<(String, BTreeMap<String, f64>)> = (0..count)
                .map(|i| (format!("f{i}"), extent.clone()))
                .collect();
            render_atlas_pdf(
                "Atlas",
                PaperSize::A4,
                Orientation::Portrait,
                150,
                5899,
                "Synthetic",
                true,
                true,
                true,
                None,
                &pages,
                &layers,
            )
        };
        let pdf = atlas(ATLAS_MAX_PAGES).unwrap().bytes;
        assert!(pdf.len() <= crate::cartography::pdf::MAX_PDF_BYTES);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 500"));
        assert_eq!(text.matches("/Type /Page\n").count(), 500);
        assert!(!text.contains("/Subtype /Image"));
        // One embedded font serves every page.
        assert_eq!(text.matches("/FontFile2").count(), 1);
        assert!(pdf.ends_with(b"%%EOF\n"));
        assert_eq!(
            atlas(ATLAS_MAX_PAGES + 1).err().unwrap().code(),
            "ATLAS_LIMIT"
        );
        assert_eq!(atlas(0).err().unwrap().code(), "ATLAS_LIMIT");
    }

    #[test]
    fn labels_ignore_the_layer_blend_mode() {
        // PNG: dark text on white survives screen blending, and the blend still applies after it.
        let mut canvas = Canvas::new(80, 20, [255, 255, 255]);
        canvas.set_blend(Blend::Screen);
        canvas.draw_text(2, 2, "Thửa 1", [15, 23, 42]);
        assert!(canvas.rgb.iter().any(|&v| v < 128), "label washed out");
        canvas.fill_rect(70, 0, 79, 19, [0, 0, 0], 255);
        assert_eq!(canvas.rgb[(5 * 80 + 75) * 3..][..3], [255, 255, 255]);

        // PDF: the point is drawn through /BM /Screen, its label through no graphics state.
        let layers = vec![styled(
            json!({"mode": "single", "label_field": "name", "style_spec": {"blend_mode": "screen"}}),
            vec![feature(
                "m",
                json!({"type": "Point", "coordinates": [50, 50]}),
            )],
        )];
        let (pdf, _) = render_test(vec![], None, false, Some(layers), PrintFormat::Pdf).unwrap();
        assert!(String::from_utf8_lossy(&pdf.bytes).contains("/BM /Screen"));
        let ops = pdf_streams(&pdf.bytes);
        let texts: Vec<&str> = ops.split("\nQ").filter(|op| op.contains(" Tj")).collect();
        assert!(texts.len() >= 2, "title and label");
        assert!(
            texts.iter().all(|op| !op.contains(" gs")),
            "text drawn blended"
        );
    }

    #[test]
    fn dense_pdf_pages_fall_back_to_raster() {
        let extent = square_extent(100.0);
        // A 2,001-vertex ring: about 100 KB of vector fill plus outline.
        let ring: Vec<[f64; 2]> = (0_i32..=2000)
            .map(|i| {
                let a = f64::from(i) / 2000.0 * std::f64::consts::TAU;
                [50.0 + 40.0 * a.cos(), 50.0 + 40.0 * a.sin()]
            })
            .collect();
        let layers = vec![styled(
            json!({"mode": "single"}),
            vec![feature(
                "ring",
                json!({"type": "Polygon", "coordinates": [ring]}),
            )],
        )];
        let pdf = |pages: usize| {
            let (w, h) = paper_dimensions_px(PaperSize::A4, Orientation::Landscape, 150).unwrap();
            let mut book = PdfBook::new(w, h, 150, pages, "PRINT_OUTPUT_LIMIT");
            add_print_page(
                &mut book,
                "Dense",
                PaperSize::A4,
                Orientation::Landscape,
                150,
                5899,
                "Synthetic",
                false,
                false,
                false,
                &extent,
                None,
                &layers,
            )
            .unwrap();
            String::from_utf8_lossy(&book.finish("Dense").unwrap()).into_owned()
        };
        // The whole file budget keeps the page vector; a 1/2000 share (about 33 KB) does not.
        let vector = pdf(1);
        assert!(!vector.contains("/Subtype /Image"));
        let raster = pdf(2000);
        assert!(raster.contains("/Subtype /Image") && raster.contains("/Width 1754"));
    }

    #[test]
    fn png_draws_markers_hatches_dashes_and_blends() {
        let ink = |c: &Canvas, x: usize, y: usize| c.rgb[(y * c.width + x) * 3..][..3].to_vec();
        let mut canvas = Canvas::new(60, 20, [255, 255, 255]);
        canvas.fill_rect(0, 0, 59, 19, [0, 0, 255], 255);
        canvas.set_blend(Blend::Multiply);
        canvas.fill_rect(0, 0, 29, 19, [255, 0, 0], 255);
        canvas.set_blend(Blend::Normal);
        assert_eq!(ink(&canvas, 5, 5), [0, 0, 0], "red multiplied over blue");
        assert_eq!(ink(&canvas, 40, 5), [0, 0, 255]);

        let mut line = Canvas::new(40, 5, [255, 255, 255]);
        line.stroke_polyline(&[(0.0, 2.0), (39.0, 2.0)], [0, 0, 0], 1, &[4.0, 3.0], None);
        let dashes: Vec<bool> = (0..12).map(|x| ink(&line, x, 2) == [0, 0, 0]).collect();
        assert_eq!(
            dashes[..9],
            [true, true, true, true, true, false, false, true, true]
        );

        let mut mark = Canvas::new(48, 48, [0, 0, 0]);
        let parts = crate::cartography::symbols::MARKERS
            .iter()
            .find(|(id, _)| *id == "boundary-mark")
            .unwrap()
            .1;
        draw_marker(&mut mark, parts, (24.0, 24.0), 48.0, [255, 0, 0], None);
        assert_eq!(ink(&mark, 24, 24), [255, 0, 0], "filled centre dot");
        assert_eq!(ink(&mark, 16, 16), [255, 255, 255], "white body");
        assert_eq!(ink(&mark, 2, 2), [0, 0, 0], "outside the marker");

        let mut hatch = Canvas::new(40, 40, [255, 255, 255]);
        let square: &[(f64, f64)] = &[(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)];
        hatch_polygon(
            &mut hatch,
            &[square],
            "horizontal",
            [0, 0, 0],
            8.0,
            [0, 0, 39, 39],
        );
        assert_eq!(ink(&hatch, 20, 8), [0, 0, 0]);
        assert_eq!(ink(&hatch, 20, 4), [255, 255, 255]);
    }

    #[test]
    fn print_dimensions_match_python_physical_page_contract() {
        assert_eq!(
            paper_dimensions_px(PaperSize::A4, Orientation::Portrait, 300).unwrap(),
            (2480, 3508)
        );
        assert_eq!(
            paper_dimensions_px(PaperSize::A4, Orientation::Landscape, 300).unwrap(),
            (3508, 2480)
        );
        assert_eq!(
            paper_dimensions_px(PaperSize::A3, Orientation::Portrait, 300).unwrap(),
            (3508, 4961)
        );
        assert!(paper_dimensions_px(PaperSize::A2, Orientation::Portrait, 300).is_err());
        assert!(paper_dimensions_px(PaperSize::A0, Orientation::Portrait, 150).is_ok());
    }

    #[test]
    fn scale_uses_actual_aspect_preserving_transform() {
        let (_, narrow) = render_test(
            vec![],
            Some(BTreeMap::from([
                ("min_x".to_owned(), 0.0),
                ("min_y".to_owned(), 0.0),
                ("max_x".to_owned(), 10.0),
                ("max_y".to_owned(), 100.0),
            ])),
            false,
            None,
            PrintFormat::Png,
        )
        .unwrap();
        let (_, wide) = render_test(
            vec![],
            Some(BTreeMap::from([
                ("min_x".to_owned(), 0.0),
                ("min_y".to_owned(), 0.0),
                ("max_x".to_owned(), 30.0),
                ("max_y".to_owned(), 100.0),
            ])),
            false,
            None,
            PrintFormat::Png,
        )
        .unwrap();
        assert_eq!(narrow.scale_denominator, wide.scale_denominator);
        assert!(narrow.scale_accuracy_note.contains("grid scale"));
        assert!(narrow.scale_accuracy_note.contains("not ground distance"));
    }

    #[test]
    fn legend_overflow_rejected_before_export() {
        let layers = (0..21)
            .map(|i| PrintLayerSnapshot {
                id: Uuid::new_v4(),
                name: format!("control-{i}"),
                layer_revision: 1,
                source_id: Uuid::new_v4(),
                content_revision: "a".repeat(64),
                schema_revision: "b".repeat(64),
                source_crs: 5899,
                transformation_operation: None,
                style: None,
                style_id: None,
                style_revision: 0,
                style_fingerprint: None,
                features: vec![],
            })
            .collect();
        let err = render_test(vec![], None, true, Some(layers), PrintFormat::Png)
            .err()
            .unwrap();
        assert_eq!(err.code(), "PRINT_LEGEND_OVERFLOW");
    }

    #[test]
    fn polygon_holes_and_pdf_png_containers_encode_cleanly() {
        let poly = PrintFeatureRow {
            feature_id: "poly-1".to_owned(),
            attributes: json!({}),
            geometry: json!({
                "type": "Polygon",
                "coordinates": [
                    [[0, 0], [100, 0], [100, 100], [0, 100], [0, 0]],
                    [[40, 40], [60, 40], [60, 60], [40, 60], [40, 40]]
                ]
            }),
        };
        let (png, frame) = render_test(vec![poly], None, false, None, PrintFormat::Png).unwrap();
        assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(
            u32::from_be_bytes(png.bytes[16..20].try_into().unwrap()),
            frame.width
        );
        assert_eq!(
            u32::from_be_bytes(png.bytes[20..24].try_into().unwrap()),
            frame.height
        );

        let (pdf, _) = render_test(vec![], None, false, None, PrintFormat::Pdf).unwrap();
        assert!(pdf.bytes.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.bytes.ends_with(b"%%EOF\n"));
    }

    #[test]
    fn blank_a4_outputs_are_deflate_compressed() {
        let (png, _) = render_test(vec![], None, true, None, PrintFormat::Png).unwrap();
        let (pdf, _) = render_test(vec![], None, true, None, PrintFormat::Pdf).unwrap();
        assert!(png.bytes.len() < 1_000_000, "png {} bytes", png.bytes.len());
        assert!(pdf.bytes.len() < 1_000_000, "pdf {} bytes", pdf.bytes.len());

        let raw: Vec<u8> = (0..200_000_u32).map(|i| (i % 7) as u8).collect();
        let packed = zlib(&raw);
        assert!(packed.len() < raw.len() / 10);
        let unpacked = miniz_oxide::inflate::decompress_to_vec_zlib(&packed).unwrap();
        assert_eq!(unpacked, raw);
        assert_eq!(crc32fast::hash(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn vietnamese_text_renders_real_glyphs() {
        use sha2::{Digest, Sha256};

        let map = noto_sans().font().charmap();
        for ch in "Bản đồ Việt Nam ạỹ".chars().filter(|c| !c.is_whitespace()) {
            assert!(map.map_unicode(ch).is_some(), "missing glyph for {ch}");
        }
        let mut canvas = Canvas::new(200, 30, [255, 255, 255]);
        canvas.draw_text(2, 2, "Bản đồ Việt Nam", [0, 0, 0]);
        let ink = canvas.rgb.iter().filter(|&&v| v < 128).count();
        assert!(ink > 50, "only {ink} dark channels");
        assert!(text_width("Bản đồ") > 0);
        canvas.draw_text_at_size(
            -9,
            8,
            "Thanh ho\u{0301}a / \u{ffff} / 🙂",
            [10, 78, 195],
            18.0,
            Some([1, 3, 125, 29]),
        );
        let png = encode_png(canvas.width as u32, canvas.height as u32, 150, &canvas.rgb);
        assert_eq!(
            hex::encode(Sha256::digest(png)),
            "a4debb0e201fff661c0b4604145a42873eca1135d41c624dfb0bba25eb9839fe",
        );
        for (title, encoded) in [
            ("Bản", "/Title <FEFF00421EA3006E>"),
            ("Map (1)", "/Title (Map (1))"),
        ] {
            let mut book = PdfBook::new(10, 10, 150, 1, "PRINT_OUTPUT_LIMIT");
            let page = book.page();
            book.add(page).unwrap();
            assert!(
                String::from_utf8_lossy(&book.finish(title).unwrap()).contains(encoded),
                "{title}"
            );
        }
    }

    #[test]
    fn long_clipped_segment_is_continuous() {
        let mut canvas = Canvas::new(200, 100, [255, 255, 255]);
        let clip = Some([10, 10, 189, 89]);
        canvas.draw_line(-1.0e7, 50.0, 1.0e7, 50.0, [0, 0, 0], 1, clip);
        for x in 0..200 {
            let idx = (50 * 200 + x) * 3;
            let inked = canvas.rgb[idx] == 0;
            assert_eq!(inked, (10..=189).contains(&x), "x={x}");
        }
        // Entirely outside the clip: nothing drawn.
        canvas.draw_line(-1.0e7, 5.0, 1.0e7, 5.0, [0, 0, 0], 1, clip);
        assert_eq!(canvas.rgb[(5 * 200 + 100) * 3], 255);
    }

    #[test]
    fn style_matching_follows_python_coercions() {
        let range = json!({
            "mode": "range",
            "style_spec": {"field": "v", "breaks": [{"min": 1, "max": 1, "color": "#ff0000"}]}
        });
        let hit = resolve_feature_color(Some(&range), &json!({"v": true}));
        assert_eq!(hit.0, "#ff0000");
        let hit = resolve_feature_color(Some(&range), &json!({"v": " 1 "}));
        assert_eq!(hit.0, "#ff0000");
        let miss = resolve_feature_color(Some(&range), &json!({"v": false}));
        assert_eq!(miss.0, "#9ca3af");

        let categorical = json!({
            "mode": "categorical",
            "style_spec": {"field": "v", "categories": [
                {"value": "1.0", "color": "#00ff00"},
                {"value": "1e-05", "color": "#0000ff"},
                {"value": "True", "color": "#123456"}
            ]}
        });
        let hit = resolve_feature_color(Some(&categorical), &json!({"v": 1.0}));
        assert_eq!(hit.0, "#00ff00");
        let hit = resolve_feature_color(Some(&categorical), &json!({"v": 0.00001}));
        assert_eq!(hit.0, "#0000ff");
        let hit = resolve_feature_color(Some(&categorical), &json!({"v": true}));
        assert_eq!(hit.0, "#123456");
    }
}
