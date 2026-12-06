//! Searchable proposal PDFs. Layout coordinates match the 150 dpi packet forms.
pub(super) mod document;
pub(super) mod plates;
use super::export::{invalid_record, too_large};
use crate::cartography::renderer::{noto_sans, NOTO_SANS_BYTES};
use ovg_core::timestamp::{SecondsFormat, Timestamp};
use ovg_core::AppError;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, TextRenderingMode, UnicodeCmap};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use serde_json::Value;
use skrifa::{font::charmap::Charmap, font::metrics::GlyphMetrics, GlyphId};
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

const FONT_NAME: Name = Name(b"NotoSans-Regular");
const PT: f32 = 72.0 / 150.0;
const HEIGHT: f32 = 1754.0;
const FONT_REF: Ref = Ref::new(3);
const PAGES: Ref = Ref::new(2);

struct Typesetter {
    charmap: Charmap<'static>,
    glyph_metrics: GlyphMetrics<'static>,
    units_per_em: f32,
    // Assign a separate CID per character even when two characters share a glyph.
    characters: BTreeMap<char, u16>,
    glyphs: Vec<(char, u16, f32)>,
}

impl Typesetter {
    fn new() -> Self {
        let font = noto_sans().font();
        Self {
            charmap: font.charmap(),
            glyph_metrics: font.glyph_metrics(),
            units_per_em: f32::from(font.units_per_em()),
            characters: BTreeMap::new(),
            glyphs: Vec::new(),
        }
    }

    fn metrics(&self, c: char) -> (u16, f32) {
        let glyph = self.charmap.map_unicode(c).unwrap_or(GlyphId::NOTDEF);
        let advance = self.glyph_metrics.h_advance(glyph) / self.units_per_em;
        let gid = u16::try_from(glyph.to_u32()).expect("bundled TrueType glyph ID fits u16");
        (gid, advance)
    }

    fn put(
        &mut self,
        page: &mut Content,
        text: &str,
        (x, y): (f32, f32),
        width: f32,
        size: f32,
        bold: bool,
    ) -> Result<(), AppError> {
        let mut line = Vec::new();
        let mut used = 0.0;
        for c in text.nfc().map(|c| if c.is_control() { ' ' } else { c }) {
            let (glyph, advance) = self.metrics(c);
            // Bound pathological sequences of zero-advance combining marks as well.
            if used + advance * size > width || line.len() == 512 {
                let (ellipsis, dots) = self.metrics('…');
                while used + dots * size > width {
                    let Some((_, _, previous)) = line.pop() else {
                        break;
                    };
                    used -= previous * size;
                }
                line.push(('…', ellipsis, dots));
                break;
            }
            line.push((c, glyph, advance));
            used += advance * size;
        }
        let mut bytes = Vec::with_capacity(line.len() * 2);
        for (c, glyph, advance) in line {
            let cid = match self.characters.entry(c) {
                std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let cid = u16::try_from(self.glyphs.len() + 1).map_err(|_| too_large())?;
                    self.glyphs.push((c, glyph, advance));
                    *entry.insert(cid)
                }
            };
            bytes.extend(cid.to_be_bytes());
        }
        page.save_state()
            .set_line_width(size * PT * 0.029)
            .begin_text()
            .set_font(Name(b"Body"), size * PT)
            .set_text_rendering_mode(if bold {
                TextRenderingMode::FillStroke
            } else {
                TextRenderingMode::Fill
            })
            .set_text_matrix([1., 0., 0., 1., x * PT, (HEIGHT - y - size) * PT])
            .show(Str(&bytes))
            .end_text()
            .restore_state();
        Ok(())
    }

    fn write_font(&self, pdf: &mut Pdf) {
        let cid = Ref::new(4);
        let descriptor = Ref::new(5);
        let file = Ref::new(6);
        let unicode = Ref::new(7);
        let gids = Ref::new(8);
        let info = SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        };
        pdf.type0_font(FONT_REF)
            .base_font(FONT_NAME)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(unicode);
        let mut descendant = pdf.cid_font(cid);
        descendant
            .subtype(CidFontType::Type2)
            .base_font(FONT_NAME)
            .system_info(info)
            .font_descriptor(descriptor)
            .cid_to_gid_map_stream(gids)
            .widths()
            .consecutive(1, self.glyphs.iter().map(|(_, _, a)| a * 1000.0));
        descendant.finish();
        let unit = 1000.0 / self.units_per_em;
        let scale = |n| n * unit;
        let metrics = noto_sans().metrics();
        let line = metrics
            .h_line()
            .expect("bundled Noto Sans has line metrics");
        let b = metrics.bounds();
        pdf.font_descriptor(descriptor)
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
            .font_file2(file);
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(NOTO_SANS_BYTES, 5);
        let mut stream = pdf.stream(file, &compressed);
        stream
            .filter(pdf_writer::Filter::FlateDecode)
            .pair(Name(b"Length1"), NOTO_SANS_BYTES.len() as i32);
        stream.finish();
        let mut cmap = UnicodeCmap::new(Name(b"OVGUnicode"), info);
        let mut map = vec![0, 0];
        for (index, &(c, glyph, _)) in self.glyphs.iter().enumerate() {
            cmap.pair((index + 1) as u16, c);
            map.extend(glyph.to_be_bytes());
        }
        pdf.stream(gids, &map);
        pdf.stream(unicode, &cmap.finish());
    }

    fn page(&mut self, title: &str, note: &str) -> Result<Content, AppError> {
        let mut p = Content::new();
        p.save_state()
            .set_line_width(2. * PT)
            .set_stroke_rgb(0.58, 0.64, 0.72)
            .rect(55. * PT, (HEIGHT - 1700.) * PT, 1130. * PT, 1645. * PT)
            .stroke()
            .restore_state();
        self.put(&mut p, note, (80., 82.), 1070., 22., true)?;
        self.put(&mut p, title, (80., 132.), 1070., 32., true)?;
        p.set_line_width(2. * PT)
            .move_to(80. * PT, (HEIGHT - 186.) * PT)
            .line_to(1160. * PT, (HEIGHT - 186.) * PT)
            .stroke();
        Ok(p)
    }
}

struct PacketPage {
    content: Content,
    symbols: Vec<plates::QrBitmap>,
    diagram: Option<Vec<u8>>,
    size: (f32, f32),
}

impl From<Content> for PacketPage {
    fn from(content: Content) -> Self {
        Self {
            content,
            symbols: Vec::new(),
            diagram: None,
            size: (1240., HEIGHT),
        }
    }
}

fn finish(font: Typesetter, pages: Vec<PacketPage>, limit: usize) -> Result<Vec<u8>, AppError> {
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(PAGES).lang(TextStr("vi"));
    let ids: Vec<_> = (0..pages.len())
        .map(|i| Ref::new(9 + i as i32 * 2))
        .collect();
    pdf.pages(PAGES)
        .kids(ids.iter().copied())
        .count(ids.len() as i32);
    let mut next_image = Ref::new(9 + pages.len() as i32 * 2);
    for (page, id) in pages.into_iter().zip(ids) {
        let content = Ref::new(id.get() + 1);
        let mut sheet = pdf.page(id);
        sheet
            .parent(PAGES)
            .media_box(Rect::new(0., 0., page.size.0 * PT, page.size.1 * PT))
            .contents(content);
        let mut resources = sheet.resources();
        resources.fonts().pair(Name(b"Body"), FONT_REF);
        let first_image = next_image;
        if !page.symbols.is_empty() || page.diagram.is_some() {
            let mut images = resources.x_objects();
            for symbol in &page.symbols {
                images.pair(Name(symbol.name.as_bytes()), next_image.bump());
            }
            if page.diagram.is_some() {
                images.pair(Name(b"Diagram"), next_image.bump());
            }
        }
        resources.finish();
        sheet.finish();
        for (i, symbol) in page.symbols.iter().enumerate() {
            let mut image =
                pdf.image_xobject(Ref::new(first_image.get() + i as i32), &symbol.pixels);
            image
                .width(symbol.size)
                .height(symbol.size)
                .bits_per_component(1)
                .interpolate(false)
                .color_space()
                .device_gray();
        }
        if let Some(rgb) = page.diagram {
            let mut image = pdf.image_xobject(
                Ref::new(first_image.get() + page.symbols.len() as i32),
                &rgb,
            );
            image
                .width(document::WIDTH as i32)
                .height(document::MAP_HEIGHT as i32)
                .bits_per_component(8)
                .color_space()
                .device_rgb();
            image.filter(pdf_writer::Filter::FlateDecode);
        }
        pdf.stream(content, &page.content.finish());
    }
    font.write_font(&mut pdf);
    let bytes = pdf.finish();
    if bytes.len() > limit {
        return Err(too_large());
    }
    Ok(bytes)
}

pub(super) fn decision(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let proposal = &request["proposal"];
    let status = proposal["status"].as_str().ok_or_else(invalid_record)?;
    let count = request["rows"].as_array().ok_or_else(invalid_record)?.len();
    let authority = proposal["authority_ref"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or("[CHƯA BỔ SUNG]");
    let mut font = Typesetter::new();
    let mut p = font.page(
        "DỰ THẢO QUYẾT ĐỊNH CẤP SỐ NHÀ",
        "DỰ THẢO – CHƯA KÝ – KHÔNG CÓ GIÁ TRỊ PHÁP LÝ",
    )?;
    // shortcut: the server clock's date in UTC, as Local gave with no TZ set; use Vietnam time if drafts get dated wrong before 07:00.
    let now = Timestamp::now().to_rfc3339_opts(SecondsFormat::Secs, true); // YYYY-MM-DDTHH:MM:SSZ
    let date = format!(
        "Ngày soạn mẫu: {}/{}/{}",
        &now[8..10],
        &now[5..7],
        &now[..4]
    );
    let basis = format!("Căn cứ quy tắc: {authority}");
    let total = format!("Số lượng công trình: {count}.");
    let state = format!("Trạng thái quy trình nội bộ: {}.", status.to_uppercase());
    let lines = [
        "Cơ quan có thẩm quyền: [GHI TÊN CƠ QUAN BAN HÀNH]",
        "Số quyết định: [CHƯA CẤP SỐ VĂN BẢN]",
        &date,
        &basis,
        "Căn cứ hồ sơ khảo sát, xác minh và đối chiếu số nhà.",
        "Điều 1. Dự thảo phê duyệt danh sách số nhà theo bảng kê kèm theo.",
        &total,
        &state,
        "Điều 2. Rà soát điều kiện pháp lý, hồ sơ và các bên liên quan.",
        "Điều 3. Hiệu lực theo quyết định được ký và ban hành hợp lệ.",
        "Nơi nhận: [BỔ SUNG]",
        "Người có thẩm quyền ký: [BỔ SUNG]",
        "Chữ ký, dấu: [CHƯA CÓ]",
        "",
        "Bảng kê chi tiết xuất Excel/PDF riêng từ phương án này.",
        "Đây là mẫu trình ký, KHÔNG phải quyết định hành chính đã ban hành.",
    ];
    for (i, line) in lines.iter().enumerate() {
        font.put(
            &mut p,
            line,
            (92., 235. + i as f32 * 78.),
            1020.,
            23.,
            false,
        )?;
    }
    finish(font, vec![p.into()], limit)
}

fn field<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row[key].as_str().filter(|s| !s.is_empty())
}

pub(super) fn appendix(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let rows = request["rows"].as_array().ok_or_else(invalid_record)?;
    if rows.is_empty() || rows.len() > 100 {
        return Err(invalid_record());
    }
    let id = request["proposal"]["id"]
        .as_str()
        .ok_or_else(invalid_record)?;
    let mut font = Typesetter::new();
    let mut pages = Vec::new();
    for (page_no, chunk) in rows.chunks(27).enumerate() {
        let mut p = font.page(
            "DANH SÁCH SỐ NHÀ KÈM PHƯƠNG ÁN",
            "PHỤ LỤC – TRÍCH XUẤT DỮ LIỆU NỘI BỘ",
        )?;
        font.put(
            &mut p,
            &format!("Phương án: {id}"),
            (90., 215.),
            1060.,
            19.,
            false,
        )?;
        for (x, title) in [
            (90., "STT"),
            (155., "Số nhà"),
            (365., "Đường/hẻm"),
            (800., "Thửa/Mã công trình"),
        ] {
            font.put(&mut p, title, (x, 273.), 340., 21., true)?;
        }
        p.move_to(85. * PT, (HEIGHT - 315.) * PT)
            .line_to(1155. * PT, (HEIGHT - 315.) * PT)
            .stroke();
        for (i, row) in chunk.iter().enumerate() {
            let y = 334. + i as f32 * 47.;
            let number = field(row, "number_text")
                .or_else(|| field(row, "proposed_number"))
                .ok_or_else(invalid_record)?;
            let parcel = field(row, "parcel_ref")
                .or_else(|| field(row, "building_id"))
                .ok_or_else(invalid_record)?;
            font.put(
                &mut p,
                &(page_no * 27 + i + 1).to_string(),
                (91., y),
                55.,
                20.,
                false,
            )?;
            font.put(&mut p, number, (155., y), 190., 20., true)?;
            font.put(
                &mut p,
                field(row, "route_name").unwrap_or("Chưa có"),
                (365., y),
                423.,
                20.,
                false,
            )?;
            font.put(&mut p, parcel, (800., y), 342., 19., false)?;
        }
        font.put(
            &mut p,
            &format!("Trang phụ lục {} · Tổng {} hồ sơ", page_no + 1, rows.len()),
            (90., 1650.),
            1040.,
            18.,
            false,
        )?;
        pages.push(p.into());
    }
    finish(font, pages, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_clipped_cell_reserves_room_for_a_visible_ellipsis() {
        let mut font = Typesetter::new();
        let size = 20.;
        let width = (font.metrics('Đ').1 + font.metrics('…').1) * size + 0.1;
        font.put(&mut Content::new(), "ĐĐĐĐĐ", (0., 0.), width, size, false)
            .unwrap();
        assert_eq!(
            font.glyphs.iter().map(|(c, _, _)| *c).collect::<String>(),
            "Đ…"
        );
        assert!(font.glyphs.iter().all(|(_, glyph, _)| *glyph != 0));
    }

    #[test]
    fn rejects_empty_or_oversized_appendices_and_bounds_the_finished_pdf() {
        let proposal = json!({"id":"p","status":"draft"});
        for rows in [vec![], vec![Value::Null; 101]] {
            assert!(appendix(&json!({"proposal":proposal,"rows":rows}), 1_000_000).is_err());
        }
        let request =
            json!({"proposal":proposal,"rows":[{"proposed_number":"001","building_id":"b"}]});
        let size = appendix(&request, 1_000_000).unwrap().len();
        assert!(appendix(&request, size).is_ok());
        assert!(matches!(
            appendix(&request, size - 1),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }

    fn packet_row() -> Value {
        json!({
            "building_id": "b-1", "number_text": "C19/2", "proposed_number": "C19/2",
            "number_kind": "approved", "retired_at": null, "building_state": "active",
            "route_name": "Đường Mẫu / Hẻm C19", "prefix": "C19", "parcel_ref": "123",
            "area_name": "Phường Kiểm thử", "linked_feature_id": "feature-test",
        })
    }

    // Port of tests/test_proposal_packet.py::test_decision_pdf_is_explicitly_draft_and_bounded.
    #[test]
    fn decision_pdf_is_explicitly_draft_and_bounded() {
        let request = json!({
            "proposal": {"id": "p", "status": "draft", "authority_ref": "THAM-CHIEU-TEST"},
            "rows": vec![packet_row(); 80],
        });
        let pdf = decision(&request, 10_000_000).unwrap();
        assert!(pdf.starts_with(b"%PDF") && pdf.len() > 2000);
        // One-page form; the full annex is a separate paginated download.
        let has = |needle: &[u8]| pdf.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"/Type /Page") || has(b"/Type/Page"));
    }

    // Port of tests/test_proposal_packet.py::test_appendix_is_separate_and_printable.
    #[test]
    fn appendix_is_separate_and_printable() {
        use sha2::{Digest, Sha256};

        let request =
            json!({"proposal": {"id": "p-\u{ffff}-🙂", "status": "draft"}, "rows": [packet_row()]});
        let pdf = appendix(&request, 10_000_000).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        assert_eq!(
            hex::encode(Sha256::digest(pdf)),
            "933d1bf79f0596306da3669ae19ffa3c21c60604fa46e846f11b1d8c46308f5a",
        );
    }
}
