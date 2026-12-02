//! Six printable, project-scoped QR plates per A4 sheet.
use super::{field, finish, invalid_record, PacketPage, Typesetter, HEIGHT, PT};
use ovg_core::AppError;
use pdf_writer::Name;
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::Value;
use uuid::Uuid;

pub(in crate::house_numbering) fn check_plate_approval(proposal: &Value) -> Result<(), AppError> {
    if proposal["status"] != "approved"
        || proposal["rule_status"] != "authoritative"
        || field(proposal, "authority_ref").is_none()
    {
        return Err(AppError::conflict(
            "APPROVAL_REQUIRED",
            "Approved proposal and authoritative rule are required",
        ));
    }
    Ok(())
}

pub(in crate::house_numbering) fn check_plate_numbers(rows: &[Value]) -> Result<(), AppError> {
    if rows.iter().any(|r| {
        r["number_kind"] != "approved"
            || !r["retired_at"].is_null()
            || r["building_state"] != "active"
            || r["number_text"] != r["proposed_number"]
    }) {
        return Err(AppError::conflict(
            "STALE_APPROVAL",
            "An approved number was changed or retired",
        ));
    }
    Ok(())
}

fn feature_error() -> AppError {
    AppError::validation("INVALID_FEATURE_ID", "Invalid GIS feature id")
}

fn house_link(org: Uuid, project: Uuid, row: &Value) -> Result<String, AppError> {
    let source = field(row, "linked_source_id")
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or_else(feature_error)?;
    let feature = field(row, "linked_feature_id").ok_or_else(feature_error)?;
    if feature.trim().is_empty()
        || feature.chars().count() > 128
        || feature.chars().any(|c| c < ' ')
    {
        return Err(feature_error());
    }
    // Existing printed links use Python quote_plus (space as +, ~ literal, * escaped).
    let encoded = url::form_urlencoded::byte_serialize(feature.as_bytes())
        .collect::<String>()
        .replace('*', "%2A")
        .replace("%7E", "~");
    Ok(format!("https://openvietgis.cloud/app?hn_org={org}&hn_project={project}&hn_source={source}&hn_feature={encoded}"))
}

pub(super) struct QrBitmap {
    pub(super) name: String,
    pub(super) size: i32,
    pub(super) pixels: Vec<u8>,
}

impl QrBitmap {
    fn new(index: usize, href: &str) -> Result<Self, AppError> {
        let code = QrCode::encode_binary(href.as_bytes(), QrCodeEcc::Medium)
            .map_err(|_| feature_error())?;
        // Four white modules on each edge. One sample per module, with smoothing disabled in the PDF.
        let size = code.size() + 8;
        let stride = (size as usize).div_ceil(8);
        let mut pixels = vec![0xff; stride * size as usize];
        for y in 0..code.size() {
            for x in 0..code.size() {
                if code.get_module(x, y) {
                    let col = x as usize + 4;
                    pixels[(y as usize + 4) * stride + col / 8] &= !(0x80 >> (col % 8));
                }
            }
        }
        Ok(Self {
            name: format!("QR{index}"),
            size,
            pixels,
        })
    }
}

pub(in crate::house_numbering::file_codec) fn encode(
    request: &Value,
    limit: usize,
) -> Result<Vec<u8>, AppError> {
    check_plate_approval(&request["proposal"])?;
    let rows = request["rows"].as_array().ok_or_else(invalid_record)?;
    if rows.is_empty() {
        return Err(AppError::validation(
            "EMPTY_PLATE_BATCH",
            "No houses in this page",
        ));
    }
    if rows.len() > 100 {
        return Err(AppError::validation(
            "INVALID_PLATE_BATCH",
            "Print at most 100 QR plates",
        ));
    }
    check_plate_numbers(rows)?;
    let scope = |key: &str| {
        field(request, key)
            .and_then(|v| Uuid::parse_str(v).ok())
            .ok_or_else(invalid_record)
    };
    let org = scope("org")?;
    let project = scope("project")?;
    let mut font = Typesetter::new();
    let mut pages = Vec::new();
    for chunk in rows.chunks(6) {
        let mut page = PacketPage::from(font.page(
            "MẪU BIỂN QR SỐ NHÀ",
            "TRA CỨU NỘI BỘ – KHÔNG THAY THẾ BIỂN CHÍNH THỨC",
        )?);
        for (i, row) in chunk.iter().enumerate() {
            let x = 80. + (i % 2) as f32 * 550.;
            let y = 234. + (i / 2) as f32 * 472.;
            let p = &mut page.content;
            p.save_state()
                .set_line_width(3. * PT)
                .set_stroke_rgb(0.20, 0.25, 0.33)
                .rect(x * PT, (HEIGHT - y - 445.) * PT, 530. * PT, 445. * PT)
                .stroke()
                .restore_state();
            let number = field(row, "number_text").ok_or_else(invalid_record)?;
            font.put(p, number, (x + 28., y + 20.), 450., 70., true)?;
            font.put(
                p,
                field(row, "route_name").unwrap_or(""),
                (x + 28., y + 117.),
                460.,
                23.,
                true,
            )?;
            let symbol = QrBitmap::new(i, &house_link(org, project, row)?)?;
            p.save_state()
                .transform([
                    245. * PT,
                    0.,
                    0.,
                    245. * PT,
                    (x + 150.) * PT,
                    (HEIGHT - y - 400.) * PT,
                ])
                .x_object(Name(symbol.name.as_bytes()))
                .restore_state();
            page.symbols.push(symbol);
            font.put(
                p,
                "Quét mã QR và đăng nhập để xem trên bản đồ",
                (x + 25., y + 407.),
                490.,
                18.,
                false,
            )?;
        }
        pages.push(page);
    }
    finish(font, pages, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rendering_requires_current_approval_for_every_number() {
        let proposal =
            json!({"status":"approved","rule_status":"authoritative","authority_ref":"QD/01"});
        let current = json!({"number_kind":"approved","building_state":"active","number_text":"001","proposed_number":"001"});
        for (key, value) in [
            ("status", "submitted"),
            ("rule_status", "draft"),
            ("authority_ref", ""),
        ] {
            let mut p = proposal.clone();
            p[key] = value.into();
            assert!(matches!(
                check_plate_approval(&p),
                Err(AppError::Conflict {
                    code: "APPROVAL_REQUIRED",
                    ..
                })
            ));
        }
        for (key, value) in [
            ("number_kind", "proposed"),
            ("retired_at", "2026-11-30"),
            ("building_state", "retired"),
            ("number_text", "002"),
        ] {
            let mut stale = current.clone();
            stale[key] = value.into();
            assert!(matches!(
                check_plate_numbers(&[current.clone(), stale]),
                Err(AppError::Conflict {
                    code: "STALE_APPROVAL",
                    ..
                })
            ));
        }
        assert!(matches!(
            encode(
                &json!({"proposal":proposal,"rows":vec![current;101]}),
                1_000_000
            ),
            Err(AppError::Validation {
                code: "INVALID_PLATE_BATCH",
                ..
            })
        ));
    }
    #[test]
    fn printed_target_preserves_feature_identity_including_unicode_and_punctuation() {
        let id = Uuid::nil();
        let row = json!({"linked_source_id":id,"linked_feature_id":"Nhà 12 & A+~*/%"});
        let href = house_link(id, id, &row).unwrap();
        assert!(href.ends_with("hn_feature=Nh%C3%A0+12+%26+A%2B~%2A%2F%25"));
        for feature in [" ", "ab\ncd", &"a".repeat(129)] {
            assert!(house_link(
                id,
                id,
                &json!({"linked_source_id":id,"linked_feature_id":feature})
            )
            .is_err());
        }
        assert!(house_link(
            id,
            id,
            &json!({"linked_source_id":id,"linked_feature_id":"🏠".repeat(128)})
        )
        .is_ok());
    }

    fn plate_row(kind: &str, source: Uuid) -> Value {
        json!({
            "building_id": Uuid::new_v4().to_string(), "number_text": "C19/2",
            "proposed_number": "C19/2", "number_kind": kind, "retired_at": null,
            "building_state": "active", "route_name": "Đường Mẫu / Hẻm C19", "prefix": "C19",
            "parcel_ref": "123", "area_name": "Phường Kiểm thử",
            "linked_source_id": source.to_string(), "linked_feature_id": "feature-test",
        })
    }

    // Port of tests/test_proposal_packet.py::test_plate_qr_requires_approval_and_valid_snapshot.
    #[test]
    fn plate_pdf_requires_approval_and_a_valid_snapshot() {
        let (org, project) = (Uuid::new_v4(), Uuid::new_v4());
        let proposal = |status: &str| {
            json!({"id": "p", "status": status, "authority_ref": "THAM-CHIEU-TEST",
                   "rule_status": "authoritative"})
        };
        let request = |status: &str, kind: &str| {
            json!({"proposal": proposal(status), "rows": [plate_row(kind, Uuid::new_v4())],
                   "org": org.to_string(), "project": project.to_string()})
        };
        assert!(matches!(
            encode(&request("draft", "approved"), 10_000_000),
            Err(AppError::Conflict {
                code: "APPROVAL_REQUIRED",
                ..
            })
        ));
        assert!(matches!(
            encode(&request("approved", "submitted"), 10_000_000),
            Err(AppError::Conflict {
                code: "STALE_APPROVAL",
                ..
            })
        ));
        let pdf = encode(&request("approved", "approved"), 10_000_000).unwrap();
        assert!(pdf.starts_with(b"%PDF") && pdf.len() > 2000);
    }

    // Port of tests/test_proposal_packet.py::test_qr_url_reaches_nginx_canonical_app_and_is_url_encoded.
    #[test]
    fn qr_url_reaches_the_canonical_app_and_is_url_encoded() {
        let (org, project, source) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let row =
            json!({"linked_source_id": source.to_string(), "linked_feature_id": "Nhà 12 & A"});
        let url = url::Url::parse(&house_link(org, project, &row).unwrap()).unwrap();
        assert_eq!(url.path(), "/app");
        let query: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            query,
            [
                ("hn_org".to_owned(), org.to_string()),
                ("hn_project".to_owned(), project.to_string()),
                ("hn_source".to_owned(), source.to_string()),
                ("hn_feature".to_owned(), "Nhà 12 & A".to_owned()),
            ]
        );
    }
}
