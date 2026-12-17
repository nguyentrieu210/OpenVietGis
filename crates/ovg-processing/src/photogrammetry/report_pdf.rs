//! SPEC 099 A4 processing report PDF in Vietnamese. Text stays vector and selectable:
//! Noto Sans (SIL OFL 1.1) is embedded as a CID font with a ToUnicode map. Figures are
//! vector paths; DSM and ortho thumbnails are Flate-compressed RGB images.
use super::report_model::{Overlap, ReportModel, Rmse};
use miniz_oxide::deflate::compress_to_vec_zlib;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, TextRenderingMode, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use skrifa::instance::{LocationRef, Size};
use skrifa::{charmap::Charmap, metrics::GlyphMetrics, FontRef, GlyphId, MetadataProvider};
use std::collections::{BTreeMap, HashMap};

// Same OFL font file the server PDFs embed (licence: apps/api-rust/assets/fonts/OFL.txt).
const FONT: &[u8] = include_bytes!("../../../../apps/api-rust/assets/fonts/NotoSans-Regular.ttf");
const FONT_NAME: Name = Name(b"NotoSans-Regular");
const W: f32 = 595.2756;
const H: f32 = 841.8898;
const M: f32 = 56.7;
const CW: f32 = W - 2. * M;
const BODY: f32 = 9.5;
/// Height of the DSM colour-ramp legend drawn under a thumbnail with `range`.
const LEGEND_H: f32 = 26.;
const LIMIT: usize = 64 << 20;
pub const NOT_RUN: &str = "Chưa chạy";
const NO_PER_CAMERA: &str = "Không có sai số từng camera: lần tối ưu camera chỉ ghi RMSE.";
pub const NOT_RECORDED: &str = "Chưa ghi nhận";
const TITLE: &str = "BÁO CÁO XỬ LÝ ẢNH FLYCAM";
const FOOTER: &str = "OpenVietGIS · Báo cáo xử lý ảnh Flycam";
// Sequential, colour-blind safe (viridis) bins for images per cell.
const BINS: [(u16, &str, [f32; 3]); 7] = [
    (1, "1", [0.267, 0.005, 0.329]),
    (2, "2", [0.267, 0.224, 0.514]),
    (3, "3", [0.192, 0.408, 0.557]),
    (4, "4", [0.129, 0.569, 0.549]),
    (5, "5", [0.208, 0.718, 0.475]),
    (6, "6–9", [0.565, 0.843, 0.263]),
    (10, "> 9", [0.992, 0.906, 0.145]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Font,
    Limit,
}

/// RGB thumbnail; `range` is the elevation range of a DSM colour ramp.
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub range: Option<[f32; 2]>,
}

fn ramp(t: f32) -> [u8; 3] {
    const STOPS: [[f32; 3]; 5] = [
        [26., 150., 65.],
        [166., 217., 106.],
        [255., 255., 191.],
        [253., 174., 97.],
        [215., 25., 28.],
    ];
    let t = t.clamp(0., 1.) * 4.;
    let i = (t as usize).min(3);
    let f = t - i as f32;
    std::array::from_fn(|k| (STOPS[i][k] + (STOPS[i + 1][k] - STOPS[i][k]) * f) as u8)
}

fn sample(width: u32, height: u32, max_side: u32) -> Option<(u32, u32, f32)> {
    if width == 0 || height == 0 || max_side == 0 {
        return None;
    }
    let s = (width.max(height) as f32 / max_side as f32).max(1.);
    let w = ((width as f32 / s) as u32).max(1);
    let h = ((height as f32 / s) as u32).max(1);
    Some((w, h, s))
}

/// Nearest-neighbour, colour-ramped DSM thumbnail. Empty cells (NaN) stay white.
pub fn dsm_thumbnail(width: u32, height: u32, z: &[f32], max_side: u32) -> Option<Thumbnail> {
    let (w, h, s) = sample(width, height, max_side)?;
    if z.len() != width as usize * height as usize {
        return None;
    }
    let (lo, hi) = z
        .iter()
        .filter(|v| v.is_finite())
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| {
            (a.min(v), b.max(v))
        });
    if !lo.is_finite() {
        return None;
    }
    let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h {
        for x in 0..w {
            let sx = (((x as f32 + 0.5) * s) as u32).min(width - 1);
            let sy = (((y as f32 + 0.5) * s) as u32).min(height - 1);
            let v = z[sy as usize * width as usize + sx as usize];
            rgb.extend(if v.is_finite() {
                ramp((v - lo) / (hi - lo).max(f32::EPSILON))
            } else {
                [255; 3]
            });
        }
    }
    Some(Thumbnail {
        width: w,
        height: h,
        rgb,
        range: Some([lo, hi]),
    })
}

/// Ortho overview composited on white.
pub fn rgba_thumbnail(width: u32, height: u32, rgba: &[u8], max_side: u32) -> Option<Thumbnail> {
    let (w, h, s) = sample(width, height, max_side)?;
    if rgba.len() != width as usize * height as usize * 4 {
        return None;
    }
    let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h {
        for x in 0..w {
            let sx = (((x as f32 + 0.5) * s) as u32).min(width - 1) as usize;
            let sy = (((y as f32 + 0.5) * s) as u32).min(height - 1) as usize;
            let p = &rgba[(sy * width as usize + sx) * 4..][..4];
            let a = u16::from(p[3]);
            rgb.extend((0..3).map(|k| ((u16::from(p[k]) * a + 255 * (255 - a)) / 255) as u8));
        }
    }
    Some(Thumbnail {
        width: w,
        height: h,
        rgb,
        range: None,
    })
}

/// Decimal comma, as in Vietnamese documents; never prints "-0".
pub(super) fn dec(v: f64, d: usize) -> String {
    let s = format!("{v:.d$}");
    let s = if s.bytes().all(|b| matches!(b, b'-' | b'0' | b'.')) {
        s.trim_start_matches('-').to_owned()
    } else {
        s
    };
    s.replace('.', ",")
}
pub(super) fn int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}
fn opt(v: Option<f64>, d: usize, unit: &str, missing: &str) -> String {
    v.map_or_else(
        || missing.to_owned(),
        |v| format!("{} {unit}", dec(v, d)).trim_end().to_owned(),
    )
}
fn nice(v: f64) -> f64 {
    let p = 10f64.powf(v.log10().floor());
    [1., 2., 5., 10.]
        .into_iter()
        .map(|k| k * p)
        .filter(|x| *x <= v)
        .next_back()
        .unwrap_or(p)
}

struct Typesetter {
    charmap: Charmap<'static>,
    metrics: GlyphMetrics<'static>,
    upem: f32,
    cids: BTreeMap<char, u16>,
    glyphs: Vec<(char, u16, f32)>,
}
impl Typesetter {
    fn advance(&self, c: char) -> (u16, f32) {
        let g = self.charmap.map(c).unwrap_or(GlyphId::NOTDEF);
        let a = self.metrics.advance_width(g).unwrap_or(0.) / self.upem;
        (u16::try_from(g.to_u32()).unwrap_or(0), a)
    }
    fn width(&self, s: &str, size: f32) -> f32 {
        s.chars().map(|c| self.advance(c).1).sum::<f32>() * size
    }
    /// Truncates with an ellipsis to fit `width`.
    fn fit(&self, s: &str, size: f32, width: f32) -> String {
        if self.width(s, size) <= width {
            return s.to_owned();
        }
        let mut out = String::new();
        let room = width - self.width("…", size);
        for c in s.chars() {
            if self.width(&out, size) + self.advance(c).1 * size > room {
                break;
            }
            out.push(c);
        }
        out + "…"
    }
    fn encode(&mut self, s: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(s.len() * 2);
        for c in s.chars().map(|c| if c.is_control() { ' ' } else { c }) {
            let cid = match self.cids.get(&c) {
                Some(cid) => *cid,
                None => {
                    let (g, a) = self.advance(c);
                    // At most a few hundred distinct characters reach a report.
                    let cid = self.glyphs.len() as u16 + 1;
                    self.glyphs.push((c, g, a));
                    self.cids.insert(c, cid);
                    cid
                }
            };
            out.extend(cid.to_be_bytes());
        }
        out
    }
}

struct Page {
    content: Content,
    images: Vec<usize>,
}
struct Doc {
    font: Typesetter,
    pages: Vec<Page>,
    /// Page being drawn; the title and contents pages are drawn last.
    cur: usize,
    images: Vec<(u32, u32, Vec<u8>)>,
    /// Section title and its 1-based page number.
    toc: Vec<(String, usize)>,
    y: f32,
}
#[derive(Clone, Copy)]
enum Align {
    Left,
    Right,
}
impl Doc {
    fn new() -> Result<Self, Error> {
        let font = FontRef::new(FONT).map_err(|_| Error::Font)?;
        let upem = font
            .metrics(Size::unscaled(), LocationRef::default())
            .units_per_em;
        if upem == 0 {
            return Err(Error::Font);
        }
        Ok(Self {
            font: Typesetter {
                charmap: font.charmap(),
                metrics: font.glyph_metrics(Size::unscaled(), LocationRef::default()),
                upem: f32::from(upem),
                cids: BTreeMap::new(),
                glyphs: Vec::new(),
            },
            pages: Vec::new(),
            cur: 0,
            images: Vec::new(),
            toc: Vec::new(),
            y: M,
        })
    }
    fn c(&mut self) -> &mut Content {
        &mut self.pages[self.cur].content
    }
    fn page(&mut self) {
        self.pages.push(Page {
            content: Content::new(),
            images: Vec::new(),
        });
        self.cur = self.pages.len() - 1;
        self.y = M;
    }
    fn need(&mut self, h: f32) {
        if self.y + h > H - M - 14. {
            self.page();
        }
    }
    /// Text with its baseline `y` points below the top edge.
    fn text(&mut self, s: &str, x: f32, y: f32, size: f32, bold: bool, grey: bool) {
        let bytes = self.font.encode(s);
        let shade = if grey { 0.35 } else { 0. };
        self.c()
            .save_state()
            .set_fill_rgb(shade, shade, shade)
            .set_stroke_rgb(shade, shade, shade)
            .set_line_width(size * 0.03)
            .begin_text()
            .set_font(Name(b"F0"), size)
            .set_text_rendering_mode(if bold {
                TextRenderingMode::FillStroke
            } else {
                TextRenderingMode::Fill
            })
            .set_text_matrix([1., 0., 0., 1., x, H - y])
            .show(Str(&bytes))
            .end_text()
            .restore_state();
    }
    /// Word-wrapped paragraph; `grey` for captions and notes.
    fn para(&mut self, s: &str, size: f32, grey: bool) {
        let mut line = String::new();
        for word in s.split(' ') {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && self.font.width(&next, size) > CW {
                self.need(size * 1.45);
                self.text(&line, M, self.y + size, size, false, grey);
                self.y += size * 1.45;
                line = word.to_owned();
            } else {
                line = next;
            }
        }
        self.need(size * 1.45);
        self.text(&line, M, self.y + size, size, false, grey);
        self.y += size * 1.45 + 2.;
    }
    fn section(&mut self, title: &str) {
        self.page();
        let n = self.toc.len() + 1;
        let title = format!("{n}. {title}");
        self.toc.push((title.clone(), self.pages.len()));
        self.text(&title, M, self.y + 16., 16., true, false);
        self.y += 24.;
        self.rule(self.y, 0.6);
        self.y += 12.;
    }
    fn sub(&mut self, title: &str) {
        self.need(60.);
        self.y += 4.;
        self.text(title, M, self.y + 11., 11., true, false);
        self.y += 18.;
    }
    fn rule(&mut self, y: f32, shade: f32) {
        self.c()
            .save_state()
            .set_stroke_rgb(shade, shade, shade)
            .set_line_width(0.5)
            .move_to(M, H - y)
            .line_to(W - M, H - y)
            .stroke()
            .restore_state();
    }
    fn not_run(&mut self, why: &str) {
        self.para(&format!("{NOT_RUN} — {why}."), BODY, false);
    }
    /// Columns after the first are right-aligned unless listed in `left`.
    fn table(&mut self, header: &[&str], widths: &[f32], rows: &[Vec<String>], left: &[usize]) {
        let rh = BODY * 1.7;
        let scale = CW / widths.iter().sum::<f32>();
        let mut xs = Vec::with_capacity(widths.len());
        let mut x = M;
        for w in widths {
            xs.push(x);
            x += w * scale;
        }
        let align = |i: usize| {
            if i == 0 || left.contains(&i) {
                Align::Left
            } else {
                Align::Right
            }
        };
        let head = |d: &mut Self| {
            let y = d.y;
            d.c()
                .save_state()
                .set_fill_rgb(0.92, 0.93, 0.95)
                .rect(M, H - y - rh, CW, rh)
                .fill_nonzero()
                .restore_state();
            for (i, h) in header.iter().enumerate() {
                d.cell(h, xs[i], widths[i] * scale, d.y + rh * 0.68, align(i), true);
            }
            d.y += rh;
        };
        self.need(rh * 2.);
        head(self);
        for row in rows {
            if self.y + rh > H - M - 14. {
                self.page();
                head(self);
            }
            for (i, v) in row.iter().enumerate() {
                self.cell(
                    v,
                    xs[i],
                    widths[i] * scale,
                    self.y + rh * 0.68,
                    align(i),
                    false,
                );
            }
            self.y += rh;
            self.rule(self.y, 0.82);
        }
        self.y += 8.;
    }
    fn cell(&mut self, s: &str, x: f32, w: f32, y: f32, a: Align, bold: bool) {
        let s = self.font.fit(s, BODY, w - 6.);
        let x = match a {
            Align::Left => x + 3.,
            Align::Right => x + w - 3. - self.font.width(&s, BODY),
        };
        self.text(&s, x, y, BODY, bold, false);
    }
    fn kv(&mut self, rows: Vec<(&str, String)>) {
        let rows: Vec<Vec<String>> = rows
            .into_iter()
            .map(|(k, v)| vec![k.to_owned(), v])
            .collect();
        self.table(&["Chỉ tiêu", "Giá trị"], &[0.9, 1.1], &rows, &[]);
    }
    fn caption(&mut self, s: &str) {
        self.para(s, BODY - 1., true);
    }
    fn image(&mut self, t: &Thumbnail, max_h: f32) {
        let s = (CW / t.width as f32).min(max_h / t.height as f32);
        let (w, h) = (t.width as f32 * s, t.height as f32 * s);
        // Keep the ramp legend on the image's page, clear of the page footer.
        self.need(h + 6. + if t.range.is_some() { LEGEND_H } else { 0. });
        let id = self.images.len();
        self.images
            .push((t.width, t.height, compress_to_vec_zlib(&t.rgb, 6)));
        self.pages[self.cur].images.push(id);
        let (x, y) = (M + (CW - w) / 2., H - self.y - h);
        let name = format!("Im{id}");
        self.c()
            .save_state()
            .transform([w, 0., 0., h, x, y])
            .x_object(Name(name.as_bytes()))
            .restore_state();
        self.y += h + 6.;
    }
}

fn fill(c: &mut Content, rgb: [f32; 3]) {
    c.set_fill_rgb(rgb[0], rgb[1], rgb[2]);
}
fn circle(c: &mut Content, x: f32, y: f32, r: f32) {
    let k = r * 0.5523;
    c.move_to(x + r, y)
        .cubic_to(x + r, y + k, x + k, y + r, x, y + r)
        .cubic_to(x - k, y + r, x - r, y + k, x - r, y)
        .cubic_to(x - r, y - k, x - k, y - r, x, y - r)
        .cubic_to(x + k, y - r, x + r, y - k, x + r, y)
        .close_path();
}
fn arrow(c: &mut Content, x: f32, y: f32, dx: f32, dy: f32) {
    let l = dx.hypot(dy);
    if l < 0.5 {
        return;
    }
    let (ux, uy) = (dx / l, dy / l);
    let (tx, ty) = (x + dx, y + dy);
    c.move_to(x, y)
        .line_to(tx, ty)
        .move_to(tx - 4. * ux + 2. * uy, ty - 4. * uy - 2. * ux)
        .line_to(tx, ty)
        .line_to(tx - 4. * ux - 2. * uy, ty - 4. * uy + 2. * ux)
        .stroke();
}

/// World-to-page mapping of one figure box, top-down page `y`.
struct Fig {
    x: f32,
    y: f32,
    s: f64,
    min: [f64; 2],
    max: [f64; 2],
}
impl Fig {
    fn reserve(d: &mut Doc, min: [f64; 2], max: [f64; 2], max_h: f32) -> Self {
        let (ww, wh) = ((max[0] - min[0]).max(1e-9), (max[1] - min[1]).max(1e-9));
        let s = (f64::from(CW) / ww).min(f64::from(max_h) / wh);
        let (w, h) = ((ww * s) as f32, (wh * s) as f32);
        d.need(h + 8.);
        let f = Self {
            x: M + (CW - w) / 2.,
            y: d.y,
            s,
            min,
            max,
        };
        d.c()
            .save_state()
            .set_stroke_rgb(0.6, 0.6, 0.6)
            .set_line_width(0.5)
            .rect(f.x, H - f.y - h, w, h)
            .stroke()
            .restore_state();
        d.y += h + 8.;
        f
    }
    fn at(&self, p: [f64; 2]) -> Option<(f32, f32)> {
        let inside = (0..2).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i]);
        inside.then(|| {
            let x = self.x + ((p[0] - self.min[0]) * self.s) as f32;
            let y = H - self.y - ((self.max[1] - p[1]) * self.s) as f32;
            (x, y)
        })
    }
}
/// Filled squares at the points inside the figure; no paint operator on an empty path.
fn dots(c: &mut Content, f: &Fig, points: &[[f64; 2]], side: f32) {
    let mut any = false;
    for (x, y) in points.iter().filter_map(|p| f.at(*p)) {
        c.rect(x - side / 2., y - side / 2., side, side);
        any = true;
    }
    if any {
        c.fill_nonzero();
    }
}
fn bounds(points: impl Iterator<Item = [f64; 2]>) -> Option<([f64; 2], [f64; 2])> {
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in points.filter(|p| p.iter().all(|v| v.is_finite())) {
        for i in 0..2 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    if !min[0].is_finite() {
        return None;
    }
    let pad = ((max[0] - min[0]).max(max[1] - min[1]) * 0.06).max(1.);
    Some(([min[0] - pad, min[1] - pad], [max[0] + pad, max[1] + pad]))
}

fn overlap_figure(d: &mut Doc, o: &Overlap) {
    let cells = o.width as usize * o.height as usize;
    if o.counts.len() != cells || cells == 0 || o.cell.is_nan() || o.cell <= 0. {
        d.not_run("mô hình không có lưới chồng phủ hợp lệ");
        return;
    }
    let min = [o.origin[0], o.origin[1] - f64::from(o.height) * o.cell];
    let max = [o.origin[0] + f64::from(o.width) * o.cell, o.origin[1]];
    let f = Fig::reserve(d, min, max, 330.);
    let side = (o.cell * f.s) as f32;
    let c = d.c();
    c.save_state();
    for (i, &n) in o.counts.iter().enumerate().filter(|(_, n)| **n > 0) {
        let bin = BINS.iter().rev().find(|b| n >= b.0).unwrap_or(&BINS[0]);
        let (cx, cy) = ((i % o.width as usize) as f32, (i / o.width as usize) as f32);
        fill(c, bin.2);
        c.rect(
            f.x + cx * side,
            H - f.y - (cy + 1.) * side,
            side + 0.05,
            side + 0.05,
        )
        .fill_nonzero();
    }
    fill(c, [0., 0., 0.]);
    dots(c, &f, &o.cameras, 1.6);
    c.restore_state();
    let mut x = M;
    let y = d.y + 8.;
    for (_, label, rgb) in BINS {
        let c = d.c();
        c.save_state();
        fill(c, rgb);
        c.rect(x, H - y, 14., 8.).fill_nonzero().restore_state();
        d.text(label, x + 17., y, BODY - 1., false, false);
        x += 17. + d.font.width(label, BODY - 1.) + 8.;
    }
    d.text("ảnh / ô", x, y, BODY - 1., false, true);
    let georef = o.frame.starts_with("EPSG:");
    if georef {
        let l = nice((max[0] - min[0]) / 4.);
        let px = (l * f.s) as f32;
        d.c()
            .save_state()
            .set_line_width(1.5)
            .move_to(W - M - px, H - y + 4.)
            .line_to(W - M, H - y + 4.)
            .stroke()
            .restore_state();
        let label = format!("{} m", dec(l, if l >= 1. { 0 } else { 2 }));
        d.text(&label, W - M - px, y - 7., BODY - 1., false, false);
    }
    d.y += 18.;
    d.caption(&format!(
        "Ô lưới {}: số ảnh khác nhau quan sát điểm nối trong ô. Chấm đen: tâm chụp.",
        if georef {
            format!("{} m", dec(o.cell, 2))
        } else {
            "theo đơn vị mô hình".into()
        }
    ));
    d.caption(&if georef {
        format!("Hệ tọa độ {}; phía trên là hướng Bắc lưới.", o.frame)
    } else {
        "Hệ tọa độ dựng hình cục bộ (chưa định chuẩn): không có hướng Bắc và tỷ lệ mét.".into()
    });
}

/// Points with optional horizontal error arrows. Kind 0: camera, 1: control, 2: checkpoint, 3: rejected.
fn error_figure(
    d: &mut Doc,
    points: &[([f64; 2], u8, Option<[f64; 2]>, &str)],
    context: &[[f64; 2]],
) {
    let Some((min, max)) = bounds(points.iter().map(|p| p.0).chain(context.iter().copied())) else {
        return;
    };
    let f = Fig::reserve(d, min, max, 300.);
    let worst = points
        .iter()
        .filter_map(|p| p.2)
        .map(|e| e[0].hypot(e[1]))
        .fold(0f64, f64::max);
    // Exaggeration so the largest error is drawn about 28 pt long.
    let k = if worst > 0. {
        nice(28. / (worst * f.s)).max(1.)
    } else {
        1.
    };
    let c = d.c();
    c.save_state();
    fill(c, [0.7, 0.7, 0.7]);
    dots(c, &f, context, 1.4);
    let mut labels = Vec::new();
    for (p, kind, e, id) in points {
        let Some((x, y)) = f.at(*p) else { continue };
        match *kind {
            1 => {
                fill(c, [0.13, 0.4, 0.75]);
                c.move_to(x, y + 4.)
                    .line_to(x - 3.5, y - 2.5)
                    .line_to(x + 3.5, y - 2.5);
                c.close_path().fill_nonzero();
            }
            2 => {
                fill(c, [0.9, 0.45, 0.05]);
                circle(c, x, y, 3.);
                c.fill_nonzero();
            }
            3 => {
                c.set_stroke_rgb(0.8, 0.1, 0.1).set_line_width(1.2);
                c.move_to(x - 3., y - 3.)
                    .line_to(x + 3., y + 3.)
                    .move_to(x - 3., y + 3.);
                c.line_to(x + 3., y - 3.).stroke();
            }
            _ => {
                fill(c, [0.2, 0.2, 0.2]);
                c.rect(x - 1., y - 1., 2., 2.).fill_nonzero();
            }
        }
        if let Some(e) = e {
            let s = (k * f.s) as f32;
            c.set_stroke_rgb(0.8, 0.1, 0.1).set_line_width(0.8);
            arrow(c, x, y, e[0] as f32 * s, e[1] as f32 * s);
        }
        if *kind != 0 {
            labels.push((x, y, *id));
        }
    }
    c.restore_state();
    for (x, y, id) in labels {
        let id = d.font.fit(id, 6.5, 60.);
        d.text(&id, x + 4.5, H - y + 2.5, 6.5, false, true);
    }
    d.caption(&format!(
        "Mũi tên đỏ: sai số mặt bằng, phóng đại ×{}. Khung hình rộng {} m.",
        dec(k, 0),
        dec(max[0] - min[0], 1)
    ));
}

/// One column per point set (title, count, RMSE, label for an axis not computed).
fn rmse_table(d: &mut Doc, sets: &[(&str, u64, Option<&Rmse>, &str)]) {
    let mut head = vec!["RMSE"];
    head.extend(sets.iter().map(|s| s.0));
    let mut rows = vec![vec!["Số điểm".to_owned()]];
    rows[0].extend(sets.iter().map(|s| int(s.1)));
    let axes: [(&str, fn(&Rmse) -> Option<f64>); 5] = [
        ("X (m)", |r| r.x),
        ("Y (m)", |r| r.y),
        ("Z (m)", |r| r.z),
        ("XY (m)", |r| r.xy),
        ("Tổng (m)", |r| r.total),
    ];
    for (label, axis) in axes {
        let mut row = vec![label.to_owned()];
        row.extend(sets.iter().map(|s| opt(s.2.and_then(axis), 3, "", s.3)));
        rows.push(row);
    }
    let mut widths = vec![1.];
    widths.extend(sets.iter().map(|_| 1.2));
    d.table(&head, &widths, &rows, &[]);
}

fn product_label(kind: &str) -> &str {
    match kind {
        "dense_cloud" => "Đám mây điểm dày đặc",
        "dsm" => "Mô hình số bề mặt (DSM)",
        "ortho_preview" => "Bình đồ ảnh xem trước",
        "dtm" => "Mô hình số địa hình (DTM)",
        "ortho" => "Bình đồ ảnh trực giao",
        "las" => "Đám mây điểm LAS",
        "laz" => "Đám mây điểm LAZ",
        other => other,
    }
}

/// Renders the report. Thumbnails are optional and come from finished products.
pub fn render(
    m: &ReportModel,
    dsm: Option<&Thumbnail>,
    ortho: Option<&Thumbnail>,
) -> Result<Vec<u8>, Error> {
    let mut d = Doc::new()?;
    d.page();
    d.page();
    let aligned = m.control.is_some();
    let missing = if aligned { NOT_RECORDED } else { NOT_RUN };
    let s = &m.summary;

    d.section("Tổng quan khảo sát");
    d.sub("Hình 1. Vị trí chụp và độ chồng phủ ảnh");
    overlap_figure(&mut d, &m.overlap);
    let pct = if s.images_total > 0 {
        format!(
            " ({} %)",
            dec(
                100. * f64::from(s.images_aligned) / f64::from(s.images_total),
                1
            )
        )
    } else {
        String::new()
    };
    let models: Vec<String> = m
        .cameras
        .iter()
        .map(|c| format!("{} {}×{}", c.model, c.width, c.height))
        .collect();
    d.kv(vec![
        ("Số ảnh", int(s.images_total.into())),
        (
            "Ảnh đã căn chỉnh",
            format!("{}{pct}", int(s.images_aligned.into())),
        ),
        (
            "Ảnh đã căn chỉnh có GPS trong EXIF",
            int(s.images_with_gps.into()),
        ),
        (
            "Độ cao bay trung bình",
            opt(s.flying_altitude_m, 1, "m", missing),
        ),
        (
            "Độ phân giải mặt đất (GSD)",
            opt(s.gsd_m.map(|v| v * 100.), 2, "cm/px", missing),
        ),
        (
            "Diện tích phủ",
            opt(s.coverage_area_m2.map(|v| v / 1e6), 4, "km²", missing),
        ),
        ("Điểm nối", int(m.tie_points.points)),
        ("Hình chiếu", int(m.tie_points.observations)),
        (
            "Sai số chiếu lại (RMS)",
            format!("{} px", dec(m.tie_points.reprojection_rms_px, 3)),
        ),
        ("Mô hình camera", models.join("; ")),
    ]);
    d.caption("GSD theo ảnh đã khử méo dùng để xử lý; diện tích phủ tính trên các ô có điểm nối.");

    d.section("Hiệu chỉnh camera");
    for c in &m.cameras {
        let images = c
            .images
            .map_or_else(|| NOT_RECORDED.to_owned(), |n| int(n.into()));
        d.sub(&format!(
            "Camera {} · {} · {}×{} px · {images} ảnh",
            c.id, c.model, c.width, c.height
        ));
        let rows: Vec<Vec<String>> = c
            .params
            .iter()
            .map(|p| {
                let pixel = matches!(p.name.as_str(), "f" | "fx" | "fy" | "cx" | "cy");
                let (d, unit) = if pixel { (3, " px") } else { (6, "") };
                vec![
                    p.name.clone(),
                    format!("{}{unit}", dec(p.value, d)),
                    opt(p.sigma, d, unit.trim(), "Chưa tính"),
                ]
            })
            .collect();
        d.table(
            &["Tham số", "Giá trị", "Độ lệch chuẩn σ"],
            &[1., 1.2, 1.2],
            &rows,
            &[],
        );
    }
    d.para(
        if m.optimized_id.is_some() {
            "Tham số sau tối ưu camera (mô hình Brown–Conrady: k1–k3 xuyên tâm, p1–p2 tiếp tuyến); \
             cx, cy tính từ góc trên trái ảnh. σ để trống: lần tối ưu không ghi ma trận hiệp phương sai."
        } else {
            "Tham số theo mô hình camera COLMAP của mô hình thưa gốc; cx, cy tính từ góc trên trái ảnh. \
             σ để trống: COLMAP không xuất ma trận hiệp phương sai."
        },
        BODY - 1.,
        false,
    );

    d.section("Vị trí camera");
    match &m.camera_locations {
        Some(cl) => {
            if !cl.errors.is_empty() {
                d.sub("Hình 2. Sai số vị trí camera so với GNSS");
            }
            let pts: Vec<_> = cl
                .errors
                .iter()
                .map(|e| {
                    (
                        [e.position[0], e.position[1]],
                        0u8,
                        Some(e.delta_m),
                        e.image.as_str(),
                    )
                })
                .collect();
            error_figure(&mut d, &pts, &[]);
            rmse_table(
                &mut d,
                &[(
                    &cl.source,
                    cl.compared.into(),
                    Some(&cl.rmse_m),
                    "Không so sánh",
                )],
            );
            d.para(
                "Sai số = tâm chụp ước tính trừ vị trí GNSS. Z không so sánh khi nguồn không ghi mốc cao độ.",
                BODY - 1.,
                false,
            );
            let mut worst: Vec<_> = cl.errors.iter().collect();
            worst.sort_by(|a, b| {
                b.delta_m[0]
                    .hypot(b.delta_m[1])
                    .total_cmp(&a.delta_m[0].hypot(a.delta_m[1]))
            });
            let rows: Vec<Vec<String>> = worst
                .iter()
                .take(15)
                .map(|e| {
                    vec![
                        e.image.clone(),
                        dec(e.delta_m[0], 3),
                        dec(e.delta_m[1], 3),
                        dec(e.delta_m[0].hypot(e.delta_m[1]), 3),
                    ]
                })
                .collect();
            if rows.is_empty() {
                d.para(NO_PER_CAMERA, BODY - 1., false);
            } else {
                d.sub("Các ảnh có sai số mặt bằng lớn nhất");
                d.table(
                    &["Ảnh", "ΔX (m)", "ΔY (m)", "ΔXY (m)"],
                    &[2., 1., 1., 1.],
                    &rows,
                    &[],
                );
            }
        }
        None => d.not_run(
            "cần kết quả căn chỉnh điểm khống chế theo WGS 84 / UTM và ảnh có GPS trong EXIF",
        ),
    }

    d.section("Điểm khống chế và điểm kiểm tra");
    match &m.control {
        Some(c) => {
            d.sub("Hình 3. Vị trí điểm khống chế và điểm kiểm tra");
            let check: HashMap<&str, [f64; 2]> = c
                .check_residuals
                .iter()
                .flatten()
                .chain(c.control_residuals.iter().flatten())
                .map(|r| (r.id.as_str(), [r.delta_m[0], r.delta_m[1]]))
                .collect();
            let pts: Vec<_> = c
                .marks
                .iter()
                .map(|k| {
                    let kind = if k.role != "control" {
                        2
                    } else if c.rejected_controls.contains(&k.id) {
                        3
                    } else {
                        1
                    };
                    (
                        [k.target[0], k.target[1]],
                        kind,
                        check.get(k.id.as_str()).copied(),
                        k.id.as_str(),
                    )
                })
                .collect();
            let context: &[[f64; 2]] = if m.overlap.frame.starts_with("EPSG:") {
                &m.overlap.cameras
            } else {
                &[]
            };
            error_figure(&mut d, &pts, context);
            d.caption("Tam giác xanh: điểm khống chế · tròn cam: điểm kiểm tra · X đỏ: khống chế bị loại · chấm xám: tâm chụp.");
            // Only estimated controls enter the control RMSE.
            let controls = c.control_residuals.as_ref().map_or_else(
                || c.marks.iter().filter(|k| k.role == "control").count(),
                Vec::len,
            ) as u64;
            let check_rmse = c.check_rmse_m.unwrap_or(Rmse {
                z: Some(c.check_z_rmse_m),
                xy: Some(c.check_xy_rmse_m),
                ..Rmse::default()
            });
            rmse_table(
                &mut d,
                &[
                    (
                        "Điểm khống chế",
                        controls,
                        c.control_rmse_m.as_ref(),
                        NOT_RECORDED,
                    ),
                    (
                        "Điểm kiểm tra",
                        c.check_count.into(),
                        Some(&check_rmse),
                        NOT_RECORDED,
                    ),
                ],
            );
            d.para(
                &format!(
                    "Sai số 3D lớn nhất tại điểm kiểm tra: {}.",
                    if c.check_count == 0 {
                        NOT_RECORDED.into()
                    } else {
                        format!("{} m", dec(c.check_max_3d_m, 3))
                    }
                ),
                BODY,
                false,
            );
            d.para(
                &format!(
                    "Điểm khống chế bị loại khi khớp: {}.",
                    if c.rejected_controls.is_empty() {
                        "Không có".into()
                    } else {
                        c.rejected_controls.join(", ")
                    }
                ),
                BODY,
                false,
            );
            d.sub("Danh sách điểm");
            let rows: Vec<Vec<String>> = c
                .marks
                .iter()
                .map(|k| {
                    vec![
                        k.id.clone(),
                        if k.role == "control" {
                            "Khống chế"
                        } else {
                            "Kiểm tra"
                        }
                        .into(),
                        dec(k.target[0], 3),
                        dec(k.target[1], 3),
                        dec(k.target[2], 3),
                        dec(k.sigma_m, 3),
                        int(k.images.into()),
                    ]
                })
                .collect();
            d.table(
                &[
                    "Mã",
                    "Vai trò",
                    "E (m)",
                    "N (m)",
                    "Z (m)",
                    "σ (m)",
                    "Số ảnh",
                ],
                &[1.2, 1., 1.3, 1.4, 1., 0.8, 0.7],
                &rows,
                &[1],
            );
            for (title, list, why) in [
                (
                    "Sai số điểm khống chế",
                    &c.control_residuals,
                    "quy trình căn chỉnh hiện chưa lưu sai số từng điểm khống chế.",
                ),
                (
                    "Sai số điểm kiểm tra",
                    &c.check_residuals,
                    "kết quả căn chỉnh chỉ lưu số liệu tổng hợp.",
                ),
            ] {
                d.sub(title);
                let Some(list) = list else {
                    d.para(&format!("{NOT_RECORDED}: {why}"), BODY, false);
                    continue;
                };
                let mut list: Vec<_> = list.iter().collect();
                list.sort_by(|a, b| b.distance_m.total_cmp(&a.distance_m));
                let rows: Vec<Vec<String>> = list
                    .iter()
                    .map(|r| {
                        let mut row = vec![r.id.clone()];
                        row.extend(r.delta_m.iter().map(|v| dec(*v, 3)));
                        row.push(dec(r.distance_m, 3));
                        row
                    })
                    .collect();
                d.table(
                    &["Mã", "ΔE (m)", "ΔN (m)", "ΔZ (m)", "3D (m)"],
                    &[1.4, 1., 1., 1., 1.],
                    &rows,
                    &[],
                );
            }
            d.caption("Sai số = tọa độ mô hình sau căn chỉnh trừ tọa độ sổ đo.");
        }
        None => d.not_run("chưa nhập điểm khống chế và căn chỉnh mô hình"),
    }

    d.section("Điểm nối");
    let t = &m.tie_points;
    d.kv(vec![
        ("Số điểm nối", int(t.points)),
        ("Số hình chiếu", int(t.observations)),
        ("Hình chiếu trung bình mỗi điểm", dec(t.per_point, 2)),
        ("Hình chiếu trung bình mỗi ảnh", dec(t.per_image, 1)),
        (
            "Sai số chiếu lại trung bình",
            format!("{} px", dec(t.reprojection_mean_px, 3)),
        ),
        (
            "Sai số chiếu lại RMS",
            format!("{} px", dec(t.reprojection_rms_px, 3)),
        ),
        (
            "Sai số chiếu lại lớn nhất",
            format!("{} px", dec(t.reprojection_max_px, 3)),
        ),
        (
            "RMSE bình sai khối",
            opt(t.bundle_rmse_px, 3, "px", NOT_RECORDED),
        ),
    ]);
    d.caption("Sai số chiếu lại do COLMAP ghi cho từng điểm của mô hình thưa.");

    d.section("Hệ tọa độ");
    match &m.crs {
        Some(c) => d.kv(vec![
            (
                "Hệ tọa độ mặt bằng",
                format!("EPSG:{} · {}", c.epsg, c.name),
            ),
            ("Mốc cao độ (người dùng khai báo)", c.vertical_datum.clone()),
            (
                "Mô hình geoid",
                c.geoid.clone().unwrap_or_else(|| NOT_RECORDED.into()),
            ),
        ]),
        None => d.not_run("mô hình chưa căn chỉnh theo hệ tọa độ dự án"),
    }

    d.section("Thông số xử lý");
    if m.parameters.is_empty() {
        d.para(NOT_RECORDED, BODY, false);
    } else {
        let rows: Vec<Vec<String>> = m
            .parameters
            .iter()
            .map(|p| vec![p.stage.clone(), p.name.clone(), p.value.clone()])
            .collect();
        d.table(
            &["Bước", "Thông số", "Giá trị"],
            &[1., 1.6, 1.4],
            &rows,
            &[1],
        );
    }
    d.sub("Thời gian xử lý");
    match &m.timings {
        Some(t) => {
            let rows: Vec<Vec<String>> = t
                .iter()
                .map(|t| vec![t.stage.clone(), format!("{} s", dec(t.seconds, 1))])
                .collect();
            d.table(&["Bước", "Thời gian"], &[2., 1.], &rows, &[]);
        }
        None => d.para(
            &format!("{NOT_RECORDED}: các bước xử lý hiện chưa lưu thời gian chạy."),
            BODY,
            false,
        ),
    }

    d.section("Sản phẩm");
    match &m.products {
        Some(p) if !p.is_empty() => {
            let rows: Vec<Vec<String>> = p
                .iter()
                .map(|p| {
                    vec![
                        product_label(&p.kind).into(),
                        opt(p.gsd_m.map(|v| v * 100.), 2, "cm/px", "—"),
                        p.size_px.map_or_else(
                            || "—".into(),
                            |s| format!("{} × {}", int(s[0].into()), int(s[1].into())),
                        ),
                        p.extent.map_or_else(
                            || "—".into(),
                            |e| format!("{} × {} m", dec(e[2] - e[0], 1), dec(e[3] - e[1], 1)),
                        ),
                        p.points.map_or_else(|| "—".into(), int),
                    ]
                })
                .collect();
            d.table(
                &[
                    "Sản phẩm",
                    "Độ phân giải",
                    "Kích thước (px)",
                    "Phạm vi",
                    "Số điểm",
                ],
                &[1.8, 1., 1.1, 1.3, 1.],
                &rows,
                &[],
            );
            let mut note: Vec<String> = p
                .iter()
                .filter_map(|p| {
                    p.epsg
                        .map(|e| format!("EPSG:{e} · mốc cao độ {}.", p.vertical_datum))
                })
                .take(1)
                .collect();
            if p.iter().any(|p| p.epsg.is_none()) {
                note.push("Đám mây điểm dày đặc ở hệ dựng hình cục bộ.".into());
            }
            d.caption(&note.join(" "));
            if let Some(t) = dsm {
                d.sub("Hình 4. Mô hình số bề mặt (DSM)");
                d.image(t, 280.);
                if let Some([lo, hi]) = t.range {
                    let (x, y) = (M, d.y + 4.);
                    for i in 0..50 {
                        let rgb = ramp(i as f32 / 49.).map(|v| f32::from(v) / 255.);
                        let c = d.c();
                        c.save_state();
                        fill(c, rgb);
                        c.rect(x + i as f32 * 3., H - y - 8., 3.1, 8.)
                            .fill_nonzero()
                            .restore_state();
                    }
                    d.text(
                        &format!("{} m", dec(f64::from(lo), 2)),
                        x,
                        y + 18.,
                        BODY - 1.,
                        false,
                        false,
                    );
                    let hi = format!("{} m", dec(f64::from(hi), 2));
                    let w = d.font.width(&hi, BODY - 1.);
                    d.text(&hi, x + 150. - w, y + 18., BODY - 1., false, false);
                    d.y += LEGEND_H;
                }
            }
            if let Some(t) = ortho {
                d.sub("Hình 5. Bình đồ ảnh xem trước");
                d.image(t, 280.);
            }
        }
        _ => d.not_run("chưa tạo đám mây điểm dày đặc, DSM và bình đồ ảnh"),
    }

    d.section("Lưới tam giác (mesh)");
    match &m.mesh {
        Some(x) => d.kv(vec![
            ("Số đỉnh", int(x.vertices)),
            ("Số mặt", int(x.faces)),
            (
                "Kích thước texture",
                x.texture_px.map_or_else(
                    || NOT_RECORDED.into(),
                    |t| format!("{} × {} px", int(t[0].into()), int(t[1].into())),
                ),
            ),
        ]),
        None => d.not_run("chưa dựng lưới tam giác"),
    }

    // Title and contents pages (0 and 1) are drawn last, once page numbers are known.
    (d.cur, d.y) = (0, 150.);
    d.text(TITLE, M, d.y, 22., true, false);
    d.y += 26.;
    d.text(
        "Báo cáo xử lý đo ảnh · OpenVietGIS Desktop",
        M,
        d.y,
        12.,
        false,
        true,
    );
    d.y += 30.;
    let crs = m.crs.as_ref();
    d.kv(vec![
        ("Ngày lập (UTC)", m.created_utc.clone()),
        ("Mô hình thưa", m.sparse_id.clone()),
        (
            if m.optimized_id.is_some() {
                "Tối ưu camera"
            } else {
                "Căn chỉnh theo điểm khống chế"
            },
            m.control
                .as_ref()
                .map_or_else(|| NOT_RUN.into(), |c| c.alignment_id.clone()),
        ),
        (
            "Hệ tọa độ",
            crs.map_or_else(
                || NOT_RUN.into(),
                |c| format!("EPSG:{} · {}", c.epsg, c.name),
            ),
        ),
        (
            "Mốc cao độ",
            crs.map_or_else(|| NOT_RUN.into(), |c| c.vertical_datum.clone()),
        ),
        (
            "Ảnh đã căn chỉnh / tổng số",
            format!(
                "{} / {}",
                int(s.images_aligned.into()),
                int(s.images_total.into())
            ),
        ),
    ]);
    // A full hash does not fit a table cell at body size.
    for (label, hash) in [
        ("bộ ảnh đầu vào", &m.input_sha256),
        ("mô hình", &m.model_sha256),
    ] {
        d.para(&format!("SHA-256 {label}: {hash}"), BODY - 1.5, false);
    }
    d.y += 6.;
    d.para(
        "Mọi số liệu trong báo cáo do quy trình xử lý OpenVietGIS tính và lưu lại. \
         «Chưa chạy»: bước xử lý chưa thực hiện. «Chưa ghi nhận»: quy trình hiện chưa lưu giá trị này. \
         Báo cáo không thay thế biên bản nghiệm thu có chữ ký.",
        BODY,
        false,
    );
    (d.cur, d.y) = (1, M);
    d.text("Mục lục", M, d.y + 16., 16., true, false);
    d.y += 40.;
    for (title, page) in d.toc.clone() {
        d.text(&title, M, d.y, 11., false, false);
        let n = page.to_string();
        let w = d.font.width(&n, 11.);
        d.text(&n, W - M - w, d.y, 11., false, false);
        d.y += 20.;
    }
    let n = d.pages.len();
    for i in 0..n {
        d.cur = i;
        d.text(FOOTER, M, H - M + 20., 7.5, false, true);
        let label = format!("Trang {}/{n}", i + 1);
        let w = d.font.width(&label, 7.5);
        d.text(&label, W - M - w, H - M + 20., 7.5, false, true);
    }
    finish(d)
}

fn finish(d: Doc) -> Result<Vec<u8>, Error> {
    let mut pdf = Pdf::new();
    let (catalog, tree, font, cid, descriptor, file, unicode, gids, info) = (
        Ref::new(1),
        Ref::new(2),
        Ref::new(3),
        Ref::new(4),
        Ref::new(5),
        Ref::new(6),
        Ref::new(7),
        Ref::new(8),
        Ref::new(9),
    );
    let mut next = Ref::new(10);
    let pages: Vec<(Ref, Ref)> = d.pages.iter().map(|_| (next.bump(), next.bump())).collect();
    let images: Vec<Ref> = d.images.iter().map(|_| next.bump()).collect();
    pdf.catalog(catalog).pages(tree).lang(TextStr("vi"));
    pdf.document_info(info)
        .title(TextStr("Báo cáo xử lý ảnh Flycam"))
        .producer(TextStr("OpenVietGIS"));
    pdf.pages(tree)
        .kids(pages.iter().map(|p| p.0))
        .count(pages.len() as i32);
    for (page, (id, content)) in d.pages.into_iter().zip(&pages) {
        let mut p = pdf.page(*id);
        p.parent(tree)
            .media_box(Rect::new(0., 0., W, H))
            .contents(*content);
        let mut res = p.resources();
        res.fonts().pair(Name(b"F0"), font);
        if !page.images.is_empty() {
            let names: Vec<String> = page.images.iter().map(|i| format!("Im{i}")).collect();
            let mut x = res.x_objects();
            for (name, i) in names.iter().zip(&page.images) {
                x.pair(Name(name.as_bytes()), images[*i]);
            }
        }
        res.finish();
        p.finish();
        let z = compress_to_vec_zlib(&page.content.finish(), 6);
        pdf.stream(*content, &z).filter(Filter::FlateDecode);
    }
    for ((w, h, z), id) in d.images.iter().zip(&images) {
        let mut image = pdf.image_xobject(*id, z);
        image
            .width(*w as i32)
            .height(*h as i32)
            .bits_per_component(8);
        image.color_space().device_rgb();
        image.filter(Filter::FlateDecode);
    }
    let f = &d.font;
    let sys = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };
    pdf.type0_font(font)
        .base_font(FONT_NAME)
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(unicode);
    let mut desc = pdf.cid_font(cid);
    desc.subtype(CidFontType::Type2)
        .base_font(FONT_NAME)
        .system_info(sys)
        .font_descriptor(descriptor)
        .cid_to_gid_map_stream(gids)
        .widths()
        .consecutive(1, f.glyphs.iter().map(|g| g.2 * 1000.));
    desc.finish();
    let fr = FontRef::new(FONT).map_err(|_| Error::Font)?;
    let metrics = fr.metrics(Size::unscaled(), LocationRef::default());
    let u = 1000. / f.upem;
    let b = metrics.bounds.unwrap_or_default();
    pdf.font_descriptor(descriptor)
        .name(FONT_NAME)
        .flags(FontFlags::SYMBOLIC)
        .bbox(Rect::new(
            b.x_min * u,
            b.y_min * u,
            b.x_max * u,
            b.y_max * u,
        ))
        .ascent(metrics.ascent * u)
        .descent(metrics.descent * u)
        .cap_height(metrics.cap_height.unwrap_or(metrics.ascent) * u)
        .italic_angle(0.)
        .stem_v(80.)
        .font_file2(file);
    pdf.stream(file, &compress_to_vec_zlib(FONT, 6))
        .filter(Filter::FlateDecode)
        .pair(Name(b"Length1"), FONT.len() as i32);
    let mut cmap = UnicodeCmap::new(Name(b"OVGUnicode"), sys);
    let mut map = vec![0, 0];
    for (i, &(c, g, _)) in f.glyphs.iter().enumerate() {
        cmap.pair(i as u16 + 1, c);
        map.extend(g.to_be_bytes());
    }
    pdf.stream(gids, &map);
    pdf.stream(unicode, &cmap.finish());
    let bytes = pdf.finish();
    if bytes.len() > LIMIT {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photogrammetry::report_model::*;

    fn find(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
        h.get(from..)?
            .windows(n.len())
            .position(|w| w == n)
            .map(|i| i + from)
    }
    /// Minimal text extraction from the finished bytes: ToUnicode pairs plus the
    /// literal strings shown by each page content stream, in page order.
    fn extract(pdf: &[u8]) -> Vec<String> {
        let mut map = HashMap::new();
        let mut at = 0;
        while let Some(s) = find(pdf, b"beginbfchar\n", at) {
            let e = find(pdf, b"endbfchar", s).unwrap();
            for line in String::from_utf8_lossy(&pdf[s + 12..e]).lines() {
                let hex: Vec<&str> = line
                    .split(['<', '>', ' '])
                    .filter(|x| !x.is_empty())
                    .collect();
                let cid = u16::from_str_radix(hex[0], 16).unwrap();
                let c = char::from_u32(u32::from_str_radix(hex[1], 16).unwrap()).unwrap();
                map.insert(cid, c);
            }
            at = e;
        }
        let mut pages = Vec::new();
        at = 0;
        while let Some(s) = find(pdf, b">>\nstream\n", at) {
            let e = find(pdf, b"\nendstream\nendobj", s).unwrap();
            at = e;
            let Ok(raw) = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[s + 10..e]) else {
                continue;
            };
            if find(&raw, b"/F0 ", 0).is_none() {
                continue;
            }
            let (mut text, mut i) = (String::new(), 0);
            let show = |bytes: &[u8], text: &mut String| {
                text.extend(
                    bytes
                        .chunks(2)
                        .map(|c| map[&u16::from_be_bytes([c[0], c[1]])]),
                );
                text.push('\n');
            };
            while i < raw.len() {
                // pdf-writer writes non-ASCII byte strings as hex strings.
                if raw[i] == b'<' {
                    let e = find(&raw, b">", i).unwrap();
                    let hex = std::str::from_utf8(&raw[i + 1..e]).unwrap();
                    let bytes: Vec<u8> = (0..hex.len())
                        .step_by(2)
                        .map(|k| u8::from_str_radix(&hex[k..k + 2], 16).unwrap())
                        .collect();
                    show(&bytes, &mut text);
                    i = e + 1;
                    continue;
                }
                if raw[i] != b'(' {
                    i += 1;
                    continue;
                }
                let (mut depth, mut bytes) = (1, Vec::new());
                i += 1;
                while depth > 0 {
                    let b = raw[i];
                    i += 1;
                    match b {
                        b'\\' => {
                            let e = raw[i];
                            i += 1;
                            bytes.push(match e {
                                b'n' => b'\n',
                                b'r' => b'\r',
                                b't' => b'\t',
                                b'b' => 8,
                                b'f' => 12,
                                b'0'..=b'7' => {
                                    let mut v = u32::from(e - b'0');
                                    for _ in 0..2 {
                                        if (b'0'..=b'7').contains(&raw[i]) {
                                            v = v * 8 + u32::from(raw[i] - b'0');
                                            i += 1;
                                        }
                                    }
                                    v as u8
                                }
                                other => other,
                            });
                        }
                        b'(' => {
                            depth += 1;
                            bytes.push(b);
                        }
                        b')' => {
                            depth -= 1;
                            if depth > 0 {
                                bytes.push(b);
                            }
                        }
                        _ => bytes.push(b),
                    }
                }
                show(&bytes, &mut text);
            }
            pages.push(text);
        }
        pages
    }

    fn full() -> ReportModel {
        let mut m = ReportModel {
            schema: SCHEMA.into(),
            created_utc: "2026-12-05T08:00:00Z".into(),
            sparse_id: "11111111-1111-4111-8111-111111111111".into(),
            input_sha256: "b".repeat(64),
            model_sha256: "a".repeat(64),
            summary: Summary {
                images_total: 120,
                images_aligned: 118,
                images_with_gps: 120,
                flying_altitude_m: Some(98.5),
                gsd_m: Some(0.0254),
                coverage_area_m2: Some(412_000.),
            },
            cameras: vec![Calibration {
                id: 1,
                model: "SIMPLE_RADIAL".into(),
                width: 5472,
                height: 3648,
                images: Some(118),
                params: vec![Param {
                    name: "k1".into(),
                    value: -0.0123,
                    sigma: None,
                }],
            }],
            tie_points: TiePoints {
                points: 85_000,
                observations: 410_000,
                per_point: 4.82,
                per_image: 3474.6,
                reprojection_mean_px: 0.61,
                reprojection_rms_px: 0.74,
                reprojection_max_px: 3.9,
                bundle_rmse_px: None,
            },
            overlap: Overlap {
                frame: "EPSG:32648".into(),
                origin: [583_900., 2_329_400.],
                cell: 10.,
                width: 3,
                height: 2,
                counts: vec![0, 3, 12, 1, 6, 2],
                cameras: vec![[583_915., 2_329_385.]],
            },
            ..Default::default()
        };
        m.camera_locations = Some(CameraLocations {
            source: "EXIF GPS".into(),
            compared: 1,
            rmse_m: Rmse::of([[Some(1.2), Some(-0.8), None]]),
            errors: vec![CameraError {
                image: "image_000001.jpg".into(),
                position: [583_915., 2_329_385., 140.],
                delta_m: [1.2, -0.8],
                dz_m: None,
            }],
        });
        let residuals = vec![Residual {
            id: "K01".into(),
            delta_m: [0.012, -0.02, 0.031],
            distance_m: 0.039,
        }];
        m.control = Some(Control {
            alignment_id: "22222222-2222-4222-8222-222222222222".into(),
            marks: vec![
                Mark {
                    id: "G01".into(),
                    role: "control".into(),
                    target: [583_910., 2_329_390., 12.45],
                    sigma_m: 0.03,
                    images: 6,
                },
                Mark {
                    id: "K01".into(),
                    role: "checkpoint".into(),
                    target: [583_925., 2_329_380., 13.1],
                    sigma_m: 0.03,
                    images: 5,
                },
            ],
            check_count: 1,
            check_xy_rmse_m: 0.023,
            check_z_rmse_m: 0.031,
            check_max_3d_m: 0.039,
            check_rmse_m: Some(Rmse::of_residuals(&residuals)),
            check_residuals: Some(residuals),
            ..Default::default()
        });
        m.crs = Some(Crs {
            epsg: 32648,
            name: crs_name(32648),
            vertical_datum: "Hòn Dấu".into(),
            geoid: None,
        });
        m.products = Some(vec![Product {
            id: "p".into(),
            kind: "dsm".into(),
            epsg: Some(32648),
            vertical_datum: "Hòn Dấu".into(),
            gsd_m: Some(0.05),
            size_px: Some([1000, 800]),
            extent: Some([583_900., 2_329_340., 583_950., 2_329_380.]),
            points: None,
            bytes: None,
        }]);
        m
    }

    #[test]
    fn vietnamese_text_extracts_from_the_pdf_bytes() {
        let z: Vec<f32> = (0..64)
            .map(|v| if v == 5 { f32::NAN } else { v as f32 })
            .collect();
        let dsm = dsm_thumbnail(8, 8, &z, 4).unwrap();
        assert_eq!((dsm.width, dsm.height, dsm.rgb.len()), (4, 4, 48));
        let ortho = rgba_thumbnail(2, 1, &[255, 0, 0, 255, 0, 0, 0, 0], 512).unwrap();
        assert_eq!(ortho.rgb, [255, 0, 0, 255, 255, 255]);
        let pdf = render(&full(), Some(&dsm), Some(&ortho)).unwrap();
        if let Ok(p) = std::env::var("OVG_REPORT_PDF_OUT") {
            std::fs::write(p, &pdf).unwrap();
        }
        assert!(pdf.starts_with(b"%PDF") && pdf.len() < LIMIT);
        assert!(find(&pdf, b"/MediaBox [0 0 595.2756 841.8898]", 0).is_some());
        let pages = extract(&pdf);
        let all = pages.join("\n");
        for s in [
            TITLE,
            "Mục lục",
            "1. Tổng quan khảo sát",
            "2. Hiệu chỉnh camera",
            "Điểm khống chế và điểm kiểm tra",
            "Hòn Dấu",
            "WGS 84 / UTM zone 48N",
            "-0,012300",
            "0,039",
            "Độ phân giải mặt đất (GSD)",
            "2,54 cm/px",
            "Không so sánh",
            "Mô hình số bề mặt (DSM)",
            "X (m)\nChưa ghi nhận\n0,012",
            format!("SHA-256 mô hình: {}", "a".repeat(64)).as_str(),
        ] {
            assert!(all.contains(s), "missing {s:?}");
        }
        assert!(!all.contains('…'), "a value was truncated");
        // Every character drawn maps to a real glyph of the embedded font.
        let font = FontRef::new(FONT).unwrap().charmap();
        let missing: Vec<char> = all
            .chars()
            .filter(|c| *c != '\n' && font.map(*c).is_none())
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        // TOC page numbers point at the page that starts with that heading.
        let toc = &pages[1];
        let mut sections = 0;
        for (i, page) in pages.iter().enumerate().skip(2) {
            let heading = page.lines().next().unwrap();
            if let Some(entry) = toc.lines().position(|l| l == heading) {
                assert_eq!(
                    toc.lines().nth(entry + 1),
                    Some((i + 1).to_string().as_str())
                );
                sections += 1;
            }
        }
        assert_eq!(sections, 9);
        assert!(pages[0].contains(&format!("Trang 1/{}", pages.len())));
    }

    #[test]
    fn stages_that_did_not_run_say_so_without_numbers() {
        let mut m = full();
        (m.control, m.camera_locations, m.crs, m.products) = (None, None, None, None);
        m.summary.flying_altitude_m = None;
        m.summary.gsd_m = None;
        m.summary.coverage_area_m2 = None;
        m.overlap.frame = "local".into();
        let all = extract(&render(&m, None, None).unwrap()).join("\n");
        for s in [
            "Độ cao bay trung bình\nChưa chạy",
            "Chưa chạy — chưa nhập điểm khống chế",
            "Chưa chạy — chưa tạo đám mây điểm dày đặc",
            "Chưa chạy — chưa dựng lưới tam giác",
            "Thời gian xử lý",
            "Chưa ghi nhận: các bước xử lý hiện chưa lưu thời gian chạy.",
            "Hệ tọa độ dựng hình cục bộ",
        ] {
            assert!(all.contains(s), "missing {s:?}");
        }
        assert!(!all.contains("NaN") && !all.contains("inf"));
    }

    #[test]
    fn dsm_legend_space_is_reserved_with_its_image() {
        let thumb = |range| Thumbnail {
            width: 2,
            height: 1,
            rgb: vec![0; 6],
            range,
        };
        // The image (CW × CW/2) fits above the footer with 10 pt spare; its legend does not.
        let start = H - M - 14. - (CW / 2. + 6.) - 10.;
        for (range, pages) in [(None, 1), (Some([0., 1.]), 2)] {
            let mut d = Doc::new().unwrap();
            d.page();
            d.y = start;
            d.image(&thumb(range), 280.);
            assert_eq!(d.pages.len(), pages, "{range:?}");
        }
    }

    #[test]
    fn numbers_use_vietnamese_separators() {
        assert_eq!(dec(-0.0004, 3), "0,000");
        assert_eq!(dec(-1.25, 2), "-1,25");
        assert_eq!(int(1_234_567), "1.234.567");
        assert_eq!(int(12), "12");
        assert_eq!(nice(37.), 20.);
        assert_eq!(nice(0.7), 0.5);
        assert!(dsm_thumbnail(2, 2, &[f32::NAN; 4], 4).is_none());
    }
}
