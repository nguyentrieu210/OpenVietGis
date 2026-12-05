use super::*;

const SURVEY: &[u8] = include_bytes!("fixtures/survey.zip");
fn request(member: Option<&str>, encoding: Option<&str>) -> Request {
    Request {
        selected_member: member.map(str::to_owned),
        declared_encoding: encoding.map(str::to_owned),
        declared_source_crs: None,
    }
}

#[test]
fn survey_catalog_and_selected_records_match_reference() {
    let expected: Value = serde_json::from_str(include_str!("fixtures/expected.json")).unwrap();
    for (member, encoding, key) in [
        (None, None, None),
        (Some("moc"), None, Some("moc")),
        (Some("moc"), Some("windows-1258"), Some("moc-chosen")),
        (Some("ranh"), None, Some("ranh")),
        (Some("tuyen"), None, Some("tuyen")),
        (Some("thieu"), None, None),
    ] {
        let mut bytes = Vec::new();
        inspect_bytes(SURVEY, request(member, encoding), &mut bytes).unwrap();
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(report["members"], expected["members"]);
        assert_eq!(
            &report["parsed"],
            key.map(|k| &expected["parsed"][k]).unwrap_or(&Value::Null)
        );
    }
}

fn parse(parts: &archive::Parts, encoding: &str) -> Result<Value, Error> {
    let member = Member::new("moc", parts, Some(encoding));
    assert!(member.reason.is_none());
    let mut out = Vec::new();
    member.parse(&request(Some("moc"), Some(encoding)), &mut out)?;
    Ok(serde_json::from_slice(&out)?)
}

#[test]
fn deleted_dbf_rows_keep_geometry_alignment_and_stale_indices_are_rejected() {
    let mut parts = archive::unpack(SURVEY).unwrap().remove("moc").unwrap();
    let dbf = parts.get_mut("dbf").unwrap();
    let start = u16::from_le_bytes(dbf[8..10].try_into().unwrap()) as usize;
    dbf[start] = b'*';
    let report = parse(&parts, "windows-1258").unwrap();
    let features = report["features"].as_array().unwrap();
    assert_eq!(features.len(), 1);
    assert_eq!(features[0]["attributes"]["Ten"], "Đông");
    assert_eq!(
        features[0]["geometry"]["coordinates"],
        json!([106.6 + 0.1, 10.7 + 0.1])
    );
    parts.get_mut("shx").unwrap()[111] ^= 1;
    assert!(matches!(
        parse(&parts, "windows-1258"),
        Err(Error::Input(_))
    ));
}

#[test]
fn explicit_encoding_and_outer_epsg_authority() {
    let parts = archive::unpack(SURVEY).unwrap();
    assert_eq!(
        parse(&parts["tuyen"], "latin-1").unwrap()["findings"][0]["code"],
        "ENCODING_CONFLICT"
    );
    assert_eq!(
        parse(&parts["moc"], "utf-8").unwrap()["findings"][0]["code"],
        "ENCODING_DECODE_FAILED"
    );
    assert_eq!(
        projection(
            br#"PROJCRS["project",BASEGEOGCRS["base",AUTHORITY["EPSG","4326"]],ID["EPSG",5899]]"#
        ),
        Some(5899)
    );
    assert_eq!(
        projection(br#"GEOGCS["WGS 84",DATUM["WGS_1984"],AUTHORITY["EPSG","9999"]]"#),
        None
    );
    assert_eq!(ovg_formats::dbf::decode_text(&[0x8a], "windows-1258"), None);
    assert_eq!(
        ovg_formats::dbf::decode_text(&[0x80], "latin-1").unwrap(),
        "\u{80}"
    );
    assert_eq!(
        ovg_formats::dbf::decode_text(&[0x80], "cp1252").unwrap(),
        "€"
    );
}

#[test]
fn polygon_parts_are_ordered_and_separate_exteriors_are_rejected() {
    let parts = &archive::unpack(SURVEY).unwrap()["ranh"];
    let mut offset = 100;
    let original = geometry::record(&parts["shp"], &parts["shx"], 0, &mut offset).unwrap();
    let normal = geometry::decode(original, 5).unwrap();
    let mut swapped = original.to_vec();
    // Two part offsets follow the counts, followed by five exterior and four interior points.
    swapped[48..52].copy_from_slice(&4u32.to_le_bytes());
    swapped[52..].rotate_left(5 * 16);
    assert_eq!(geometry::decode(&swapped, 5).unwrap(), normal);
    let mut islands = original.to_vec();
    for (i, p) in original[52 + 5 * 16..].chunks_exact(16).rev().enumerate() {
        islands[52 + (5 + i) * 16..52 + (6 + i) * 16].copy_from_slice(p);
    }
    assert_eq!(
        geometry::decode(&islands, 5).unwrap_err().0,
        "UNSUPPORTED_GEOMETRY"
    );
}
