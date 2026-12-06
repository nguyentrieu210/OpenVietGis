//! SPEC 093: vector PDF output for the print renderer. Pages receive the same drawing calls as
//! the raster canvas, in page pixels at the export DPI; one CTM maps them to points, so lines,
//! polygons, hatches, markers and text (embedded Noto Sans) stay vector. Pages are written one
//! at a time, so an atlas holds one page of drawing state plus the bounded output. A page whose
//! vector content would pass its share of the output limit is written as a raster image instead.

use std::collections::{BTreeMap, BTreeSet};

use ovg_core::AppError;
use pdf_writer::types::{
    BlendMode, CidFontType, FontFlags, LineCapStyle, LineJoinStyle, SystemInfo, UnicodeCmap,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use skrifa::GlyphId;

use super::renderer::{layout_text, noto_sans, zlib, Surface, NOTO_SANS_BYTES};
use super::symbols::{Blend, PathOp};

const CATALOG: Ref = Ref::new(1);
const PAGES: Ref = Ref::new(2);
const FONT: Ref = Ref::new(3);
const CID_FONT: Ref = Ref::new(4);
const DESCRIPTOR: Ref = Ref::new(5);
const FONT_FILE: Ref = Ref::new(6);
const TO_UNICODE: Ref = Ref::new(7);
const FONT_NAME: Name = Name(b"NotoSans-Regular");
/// Upper bound for one export file, single page or atlas.
pub(crate) const MAX_PDF_BYTES: usize = 64 * 1024 * 1024;

pub(crate) struct PdfBook {
    pdf: Pdf,
    next: Ref,
    kids: Vec<Ref>,
    glyphs: BTreeMap<u16, char>,
    states: BTreeMap<(u8, Blend), Ref>,
    /// Page size in pixels and in points, and points per page pixel.
    pixels: (u32, u32),
    size: (f32, f32),
    scale: f32,
    pages: usize,
    /// Error code once the file passes `MAX_PDF_BYTES`.
    code: &'static str,
}

impl PdfBook {
    pub(crate) fn new(width: u32, height: u32, dpi: u16, pages: usize, code: &'static str) -> Self {
        let mut pdf = Pdf::new();
        // Transparency groups and blend modes need PDF 1.4.
        pdf.set_version(1, 4);
        let scale = 72.0 / f32::from(dpi);
        Self {
            pdf,
            next: Ref::new(8),
            kids: Vec::new(),
            glyphs: BTreeMap::new(),
            states: BTreeMap::new(),
            pixels: (width, height),
            size: (width as f32 * scale, height as f32 * scale),
            scale,
            pages,
            code,
        }
    }

    /// A vector page that may use an even share of what is left of the output limit.
    pub(crate) fn page(&self) -> PdfPage {
        let mut content = Content::new();
        // Page pixels (y down) to PDF points (y up).
        content.transform([self.scale, 0.0, 0.0, -self.scale, 0.0, self.size.1]);
        content.set_line_join(LineJoinStyle::RoundJoin);
        let pages_left = self.pages.saturating_sub(self.kids.len()).max(1);
        PdfPage {
            content,
            blend: Blend::Normal,
            glyphs: BTreeMap::new(),
            states: BTreeSet::new(),
            budget: Some(MAX_PDF_BYTES.saturating_sub(self.pdf.len()) / pages_left),
        }
    }

    /// Writes a page as one Flate RGB image, as print PDFs were before SPEC 093.
    pub(crate) fn add_raster(&mut self, rgb: &[u8]) -> Result<(), AppError> {
        let (id, content_id, image_id) = (self.next.bump(), self.next.bump(), self.next.bump());
        let samples = zlib(rgb);
        let mut image = self.pdf.image_xobject(image_id, &samples);
        image.filter(Filter::FlateDecode);
        image.width(self.pixels.0 as i32);
        image.height(self.pixels.1 as i32);
        image.color_space().device_rgb();
        image.bits_per_component(8);
        image.finish();
        let mut sheet = self.pdf.page(id);
        sheet
            .parent(PAGES)
            .media_box(Rect::new(0.0, 0.0, self.size.0, self.size.1))
            .contents(content_id);
        sheet.resources().x_objects().pair(Name(b"Im0"), image_id);
        sheet.finish();
        let mut content = Content::new();
        content
            .save_state()
            .transform([self.size.0, 0.0, 0.0, self.size.1, 0.0, 0.0])
            .x_object(Name(b"Im0"))
            .restore_state();
        self.pdf.stream(content_id, &content.finish());
        self.kids.push(id);
        within_limit(self.pdf.len(), self.code)
    }

    /// Writes a finished vector page; fails once the file passes `MAX_PDF_BYTES`.
    pub(crate) fn add(&mut self, page: PdfPage) -> Result<(), AppError> {
        let id = self.next.bump();
        let content_id = self.next.bump();
        for &state in &page.states {
            if !self.states.contains_key(&state) {
                let r = self.next.bump();
                let alpha = f32::from(state.0) / 255.0;
                self.pdf
                    .ext_graphics(r)
                    .non_stroking_alpha(alpha)
                    .stroking_alpha(alpha)
                    .blend_mode(blend_mode(state.1));
                self.states.insert(state, r);
            }
        }
        let mut sheet = self.pdf.page(id);
        sheet
            .parent(PAGES)
            .media_box(Rect::new(0.0, 0.0, self.size.0, self.size.1))
            .contents(content_id);
        let mut resources = sheet.resources();
        resources.fonts().pair(Name(b"F0"), FONT);
        if !page.states.is_empty() {
            let mut states = resources.ext_g_states();
            for state in &page.states {
                states.pair(Name(state_name(*state).as_bytes()), self.states[state]);
            }
        }
        resources.finish();
        sheet.finish();
        self.pdf
            .stream(content_id, &zlib(&page.content.finish()))
            .filter(Filter::FlateDecode);
        self.kids.push(id);
        for (gid, c) in page.glyphs {
            self.glyphs.entry(gid).or_insert(c);
        }
        within_limit(self.pdf.len(), self.code)
    }

    pub(crate) fn finish(mut self, title: &str) -> Result<Vec<u8>, AppError> {
        self.pdf.catalog(CATALOG).pages(PAGES);
        self.pdf
            .pages(PAGES)
            .kids(self.kids.iter().copied())
            .count(self.kids.len() as i32);
        let info = self.next.bump();
        self.pdf
            .document_info(info)
            .title(TextStr(title))
            .producer(TextStr("OpenVietGIS"))
            .creator(TextStr("OpenVietGIS"));
        write_font(&mut self.pdf, &self.glyphs);
        let mut bytes = self.pdf.finish();
        bytes.push(b'\n');
        // The font, ToUnicode map and xref come after the last page check.
        within_limit(bytes.len(), self.code)?;
        Ok(bytes)
    }
}

const fn blend_mode(blend: Blend) -> BlendMode {
    match blend {
        Blend::Normal => BlendMode::Normal,
        Blend::Multiply => BlendMode::Multiply,
        Blend::Screen => BlendMode::Screen,
        Blend::Overlay => BlendMode::Overlay,
        Blend::Darken => BlendMode::Darken,
        Blend::Lighten => BlendMode::Lighten,
    }
}

fn state_name((alpha, blend): (u8, Blend)) -> String {
    format!("G{alpha}x{}", blend as u8)
}

fn within_limit(len: usize, code: &'static str) -> Result<(), AppError> {
    if len > MAX_PDF_BYTES {
        return Err(AppError::validation(code, "PDF output exceeds 64 MiB"));
    }
    Ok(())
}

/// Type0/CIDFontType2 Noto Sans with CID = glyph id, widths for used glyphs and a ToUnicode map
/// so labels stay searchable. The whole font is embedded (no subsetter in the dependency set).
fn write_font(pdf: &mut Pdf, glyphs: &BTreeMap<u16, char>) {
    let info = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };
    pdf.type0_font(FONT)
        .base_font(FONT_NAME)
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(CID_FONT)
        .to_unicode(TO_UNICODE);
    let font = noto_sans();
    let metrics = font.metrics();
    let unit = 1000.0 / f32::from(metrics.units_per_em());
    let advances = font.linear_glyph_metrics();
    let mut cid = pdf.cid_font(CID_FONT);
    cid.subtype(CidFontType::Type2)
        .base_font(FONT_NAME)
        .system_info(info)
        .font_descriptor(DESCRIPTOR)
        .cid_to_gid_map_predefined(Name(b"Identity"));
    let mut widths = cid.widths();
    for &gid in glyphs.keys() {
        widths.consecutive(
            gid,
            [advances.h_advance(GlyphId::new(u32::from(gid))) * unit],
        );
    }
    widths.finish();
    cid.finish();
    let scale = |n: f32| n * unit;
    let line = metrics
        .h_line()
        .expect("bundled Noto Sans has line metrics");
    let b = metrics.bounds();
    pdf.font_descriptor(DESCRIPTOR)
        .name(FONT_NAME)
        .flags(FontFlags::SYMBOLIC)
        .bbox(Rect::new(
            scale(b.x_min),
            scale(b.y_min),
            scale(b.x_max),
            scale(b.y_max),
        ))
        .ascent(scale(line.ascender))
        .descent(scale(line.descender))
        .cap_height(scale(metrics.cap_height().unwrap_or(line.ascender)))
        .italic_angle(0.)
        .stem_v(80.)
        .font_file2(FONT_FILE);
    pdf.stream(FONT_FILE, &zlib(NOTO_SANS_BYTES))
        .filter(Filter::FlateDecode)
        .pair(Name(b"Length1"), NOTO_SANS_BYTES.len() as i32);
    let mut cmap = UnicodeCmap::new(Name(b"OVGUnicode"), info);
    for (&gid, &c) in glyphs {
        cmap.pair(gid, c);
    }
    pdf.stream(TO_UNICODE, &cmap.finish());
}

/// One page of PDF drawing operators in page pixels.
pub(crate) struct PdfPage {
    content: Content,
    blend: Blend,
    glyphs: BTreeMap<u16, char>,
    states: BTreeSet<(u8, Blend)>,
    /// Estimated content bytes left; `None` once spent, after which nothing more is drawn.
    budget: Option<usize>,
}

fn rgb(color: [u8; 3]) -> [f32; 3] {
    color.map(|v| f32::from(v) / 255.0)
}

/// False when the primitive's bounds miss the clip, so off-frame features add nothing to the file.
fn visible(clip: Option<[i32; 4]>, points: impl IntoIterator<Item = (f64, f64)>, pad: f64) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in points {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    x0 <= x1
        && clip.is_none_or(|[cx0, cy0, cx1, cy1]| {
            x1 + pad >= f64::from(cx0)
                && x0 - pad <= f64::from(cx1) + 1.0
                && y1 + pad >= f64::from(cy0)
                && y0 - pad <= f64::from(cy1) + 1.0
        })
}

impl PdfPage {
    /// True when the page ran out of budget and has to be drawn raster instead.
    pub(crate) fn overflowed(&self) -> bool {
        self.budget.is_none()
    }

    /// Books one primitive with `points` path points at an upper estimate of its bytes (the
    /// q/clip/gs/Q wrapper plus coordinates); false once the page is over budget.
    fn spend(&mut self, points: usize) -> bool {
        self.budget = self
            .budget
            .and_then(|left| left.checked_sub(128 + 24 * points));
        self.budget.is_some()
    }

    /// Opens one isolated operation: clip rectangle plus alpha / blend graphics state.
    fn begin(&mut self, clip: Option<[i32; 4]>, alpha: u8) -> &mut Content {
        self.content.save_state();
        if let Some([x0, y0, x1, y1]) = clip {
            self.content
                .rect(
                    x0 as f32,
                    y0 as f32,
                    (x1 - x0 + 1) as f32,
                    (y1 - y0 + 1) as f32,
                )
                .clip_nonzero()
                .end_path();
        }
        if alpha != 255 || self.blend != Blend::Normal {
            let state = (alpha, self.blend);
            self.states.insert(state);
            self.content
                .set_parameters(Name(state_name(state).as_bytes()));
        }
        &mut self.content
    }

    fn fill_color(&mut self, clip: Option<[i32; 4]>, alpha: u8, color: [u8; 3]) -> &mut Content {
        let [r, g, b] = rgb(color);
        self.begin(clip, alpha).set_fill_rgb(r, g, b)
    }

    fn stroke_color(&mut self, clip: Option<[i32; 4]>, color: [u8; 3], width: f32) -> &mut Content {
        let [r, g, b] = rgb(color);
        self.begin(clip, 255)
            .set_stroke_rgb(r, g, b)
            .set_line_width(width)
    }
}

fn circle(content: &mut Content, cx: f32, cy: f32, r: f32) -> &mut Content {
    let k = r * 0.552_284_8;
    content
        .move_to(cx + r, cy)
        .cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r)
        .cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy)
        .cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r)
        .cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy)
        .close_path()
}

fn trace<'a>(content: &'a mut Content, path: &[PathOp]) -> &'a mut Content {
    for op in path {
        match *op {
            PathOp::Move(x, y) => content.move_to(x as f32, y as f32),
            PathOp::Line(x, y) => content.line_to(x as f32, y as f32),
            PathOp::Cubic([a, b, c, d, x, y]) => {
                content.cubic_to(a as f32, b as f32, c as f32, d as f32, x as f32, y as f32)
            }
            PathOp::Close => content.close_path(),
        };
    }
    content
}

fn path_points(path: &[PathOp]) -> impl Iterator<Item = (f64, f64)> + '_ {
    path.iter().flat_map(|op| match *op {
        PathOp::Move(x, y) | PathOp::Line(x, y) => vec![(x, y)],
        PathOp::Cubic([a, b, c, d, x, y]) => vec![(a, b), (c, d), (x, y)],
        PathOp::Close => Vec::new(),
    })
}

impl Surface for PdfPage {
    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], alpha: u8) {
        if x1 < x0 || y1 < y0 || !self.spend(2) {
            return;
        }
        self.fill_color(None, alpha, color)
            .rect(
                x0 as f32,
                y0 as f32,
                (x1 - x0 + 1) as f32,
                (y1 - y0 + 1) as f32,
            )
            .fill_nonzero()
            .restore_state();
    }

    fn stroke_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3], width: i32) {
        // The raster stroke grows inward from the pixel box, so the vector path is inset by half.
        let w = width as f32;
        let (bw, bh) = ((x1 - x0 + 1) as f32 - w, (y1 - y0 + 1) as f32 - w);
        if w <= 0.0 || bw <= 0.0 || bh <= 0.0 || !self.spend(2) {
            return;
        }
        self.stroke_color(None, color, w)
            .set_line_join(LineJoinStyle::MiterJoin)
            .rect(x0 as f32 + w / 2.0, y0 as f32 + w / 2.0, bw, bh)
            .stroke()
            .restore_state();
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
        let r = f64::from(radius) + 0.5;
        if !visible(clip, [(cx, cy)], r) || !self.spend(13) {
            return;
        }
        let content = self.fill_color(clip, alpha, color);
        circle(content, cx.round() as f32, cy.round() as f32, r as f32)
            .fill_nonzero()
            .restore_state();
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
        let r = f64::from(radius) + 0.5 - f64::from(width) / 2.0;
        if r <= 0.0 || !visible(clip, [(cx, cy)], r + f64::from(width)) || !self.spend(13) {
            return;
        }
        let content = self.stroke_color(clip, color, width as f32);
        circle(content, cx.round() as f32, cy.round() as f32, r as f32)
            .stroke()
            .restore_state();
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
        if !visible(clip, [(x0, y0), (x1, y1)], f64::from(width)) || !self.spend(2) {
            return;
        }
        // Square caps match the raster's square brush at both ends.
        self.stroke_color(clip, color, width as f32)
            .set_line_cap(LineCapStyle::ProjectingSquareCap)
            .move_to(x0 as f32, y0 as f32)
            .line_to(x1 as f32, y1 as f32)
            .stroke()
            .restore_state();
    }

    fn fill_polygon(
        &mut self,
        rings: &[&[(f64, f64)]],
        color: [u8; 3],
        alpha: u8,
        clip: Option<[i32; 4]>,
    ) {
        if !visible(clip, rings.iter().flat_map(|r| r.iter().copied()), 0.0)
            || !self.spend(rings.iter().map(|r| r.len()).sum())
        {
            return;
        }
        let content = self.fill_color(clip, alpha, color);
        for ring in rings.iter().filter(|r| r.len() >= 2) {
            content.move_to(ring[0].0 as f32, ring[0].1 as f32);
            for &(x, y) in &ring[1..] {
                content.line_to(x as f32, y as f32);
            }
            content.close_path();
        }
        content.fill_even_odd().restore_state();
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
        let font = noto_sans();
        let mut ids = Vec::new();
        let mut baseline = y as f32;
        let end = layout_text(font, text, x as f32, y as f32, size, |id, _, base, _| {
            ids.push(id);
            baseline = base;
        });
        let top_left = (f64::from(x), f64::from(y));
        let bottom_right = (f64::from(end), f64::from(y) + f64::from(size) * 1.5);
        if ids.is_empty() || !visible(clip, [top_left, bottom_right], 0.0) || !self.spend(ids.len())
        {
            return;
        }
        let mut bytes = Vec::with_capacity(ids.len() * 2);
        for (id, c) in ids
            .into_iter()
            .zip(text.chars().filter(|c| !c.is_control()))
        {
            let gid = u16::try_from(id.to_u32()).unwrap_or(0);
            self.glyphs.entry(gid).or_insert(c);
            bytes.extend(gid.to_be_bytes());
        }
        // Text ignores the layer blend so labels stay legible (screen/lighten would wash them out).
        let blend = std::mem::replace(&mut self.blend, Blend::Normal);
        // The text matrix flips glyphs back upright inside the y-down page space.
        self.fill_color(clip, 255, color)
            .begin_text()
            .set_font(Name(b"F0"), 1.0)
            .set_text_matrix([size, 0.0, 0.0, -size, x as f32, baseline])
            .show(Str(&bytes))
            .end_text()
            .restore_state();
        self.blend = blend;
    }

    fn set_blend(&mut self, blend: Blend) {
        self.blend = blend;
    }

    fn stroke_polyline(
        &mut self,
        pts: &[(f64, f64)],
        color: [u8; 3],
        width: i32,
        dash: &[f64],
        clip: Option<[i32; 4]>,
    ) {
        if pts.len() < 2
            || !visible(clip, pts.iter().copied(), f64::from(width))
            || !self.spend(pts.len() + dash.len())
        {
            return;
        }
        let w = width as f32;
        let content = self.stroke_color(clip, color, w);
        if dash.is_empty() {
            content.set_line_cap(LineCapStyle::RoundCap);
        } else {
            content.set_dash_pattern(dash.iter().map(|d| *d as f32 * w.max(1.0)), 0.0);
        }
        content.move_to(pts[0].0 as f32, pts[0].1 as f32);
        for &(x, y) in &pts[1..] {
            content.line_to(x as f32, y as f32);
        }
        content.stroke().restore_state();
    }

    fn fill_path(&mut self, path: &[PathOp], color: [u8; 3], clip: Option<[i32; 4]>) {
        if !visible(clip, path_points(path), 0.0) || !self.spend(3 * path.len()) {
            return;
        }
        let content = self.fill_color(clip, 255, color);
        trace(content, path).fill_nonzero().restore_state();
    }

    fn stroke_path(&mut self, path: &[PathOp], color: [u8; 3], width: f64, clip: Option<[i32; 4]>) {
        if !visible(clip, path_points(path), width) || !self.spend(3 * path.len()) {
            return;
        }
        let content = self
            .stroke_color(clip, color, width as f32)
            .set_line_cap(LineCapStyle::RoundCap);
        trace(content, path).stroke().restore_state();
    }
}
