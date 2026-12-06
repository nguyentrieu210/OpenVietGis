//! SPEC 090 contract tests that need no database: request parsing and bounds, CRS axis order,
//! XML well-formedness and escaping, PNG output, and the authentication gate of every route.
//! Tenant isolation, publication and revocation run through `read_as` (covered by its suites).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use roxmltree::Document;
use serde_json::json;
use tower::ServiceExt;
use uuid::Uuid;

use super::features::ItemsQuery;
use super::wfs::{self, FeatureQuery};
use super::wms::{self, InfoQuery, MapQuery};
use super::*;

const WFS_NS: &str = "http://www.opengis.net/wfs/2.0";
const OWS_NS: &str = "http://www.opengis.net/ows/1.1";
const GML_NS: &str = "http://www.opengis.net/gml/3.2";
const WMS_NS: &str = "http://www.opengis.net/wms";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema";
const HOSTILE: &str = "Đường <b>&amp;\"'</b>]]>\u{1}";

fn layer(native: u32, title: &str) -> Layer {
    Layer {
        id: Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
        title: title.to_owned(),
        native,
        family: "Point".to_owned(),
        fields: vec![
            ("name".to_owned(), "Tên".to_owned(), "text".to_owned()),
            ("pop".to_owned(), "Dân số".to_owned(), "integer".to_owned()),
        ],
        content_revision: "c1".to_owned(),
        schema_revision: "s1".to_owned(),
        extent: Some([105.0, 20.0, 106.0, 21.0]),
    }
}

fn params(query: &str) -> Params {
    Params::parse(Some(query))
}

fn bad_code<T>(result: Result<T, Fail>) -> &'static str {
    match result {
        Err(Fail::Bad(code, _)) => code,
        Err(_) => "other failure",
        Ok(_) => "accepted",
    }
}

fn find<'a, 'i>(doc: &'a Document<'i>, ns: &str, name: &str) -> roxmltree::Node<'a, 'i> {
    doc.descendants()
        .find(|node| node.has_tag_name((ns, name)))
        .unwrap_or_else(|| panic!("missing {name}"))
}

#[test]
fn crs_names_parse_with_their_axis_order() {
    for name in [
        "CRS:84",
        "OGC:CRS84",
        CRS84,
        "urn:ogc:def:crs:OGC:1.3:CRS84",
    ] {
        assert_eq!(Crs::parse(name), Some(Crs::Crs84), "{name}");
    }
    assert_eq!(Crs::parse("EPSG:4326"), Some(Crs::Epsg(4326)));
    assert_eq!(
        Crs::parse("urn:ogc:def:crs:EPSG::9210"),
        Some(Crs::Epsg(9210))
    );
    assert_eq!(
        Crs::parse("urn:ogc:def:crs:EPSG:6.9:4326"),
        Some(Crs::Epsg(4326))
    );
    assert_eq!(
        Crs::parse("http://www.opengis.net/def/crs/EPSG/0/3405"),
        Some(Crs::Epsg(3405))
    );
    for name in ["EPSG:0", "EPSG:abc", "EPSG:-4326", "foo", ""] {
        assert_eq!(Crs::parse(name), None, "{name}");
    }
    assert!(Crs::Epsg(4326).lat_first());
    assert!(Crs::Epsg(4756).lat_first());
    assert!(!Crs::Crs84.lat_first());
    assert!(!Crs::Epsg(9210).lat_first());
    assert_eq!(Crs::Crs84.code(), 4326);
    let vn = layer(9210, "L");
    assert!(Crs::Crs84.serves(&vn) && Crs::Epsg(9210).serves(&vn));
    assert!(!Crs::Epsg(3857).serves(&vn));
}

#[test]
fn bbox_parsing_rejects_malformed_and_unordered_boxes() {
    assert_eq!(parse_bbox("1,2,3,4"), Some(([1.0, 2.0, 3.0, 4.0], None)));
    assert_eq!(
        parse_bbox(" 1, 2 ,3,4,EPSG:4326"),
        Some(([1.0, 2.0, 3.0, 4.0], Some("EPSG:4326")))
    );
    for value in [
        "3,2,1,4",
        "1,4,3,2",
        "1,2,3",
        "1,2,NaN,4",
        "1,2,inf,4",
        "1,2,3,4,5,6",
        "",
    ] {
        assert_eq!(parse_bbox(value), None, "{value}");
    }
    assert_eq!(
        bbox_xy([20.0, 105.0, 21.0, 106.0], Crs::Epsg(4326)),
        [105.0, 20.0, 106.0, 21.0]
    );
    assert_eq!(
        bbox_xy([105.0, 20.0, 106.0, 21.0], Crs::Crs84),
        [105.0, 20.0, 106.0, 21.0]
    );
}

#[test]
fn axis_swap_reaches_every_position() {
    let mut point = json!([105.5, 21.0]);
    swap_axes(&mut point);
    assert_eq!(point, json!([21.0, 105.5]));
    let mut polygon = json!([[[1.0, 2.0], [3.0, 4.0], [5.0, 6.0], [1.0, 2.0]]]);
    swap_axes(&mut polygon);
    assert_eq!(
        polygon,
        json!([[[2.0, 1.0], [4.0, 3.0], [6.0, 5.0], [2.0, 1.0]]])
    );
}

#[test]
fn xml_escaping_covers_markup_quotes_and_forbidden_characters() {
    assert_eq!(
        xml(r#"<a href="x">&'</a>"#),
        "&lt;a href=&quot;x&quot;&gt;&amp;&apos;&lt;/a&gt;"
    );
    assert_eq!(xml("a\u{0}b\u{1b}c\td\u{FFFE}e"), "abc\tde");
    assert_eq!(xml("Hà Nội"), "Hà Nội");
}

#[test]
fn layer_names_round_trip_and_reject_lookalikes() {
    let l = layer(4326, "L");
    assert_eq!(Layer::parse_name(&l.name()), Some(l.id));
    assert_eq!(Layer::parse_name(&format!("ovg:{}", l.name())), Some(l.id));
    let hyphenated = format!("layer_{}", l.id);
    for name in [
        "layer_123",
        "layer_0123456789abcdef0123456789abcdeg",
        "0123456789abcdef0123456789abcdef",
        hyphenated.as_str(),
    ] {
        assert_eq!(Layer::parse_name(name), None, "{name}");
    }
}

#[test]
fn wire_layers_with_unsafe_field_ids_or_unready_sources_are_not_served() {
    let wire = |field_id: &str, state: &str| {
        json!({
            "id": Uuid::nil().to_string(),
            "name": "L",
            "source": {
                "validation_state": state,
                "content_revision": "c",
                "schema_revision": "s",
                "stored_crs": {"code": 9210},
                "schema": {
                    "geometry_family": "Polygon",
                    "fields": [{"field_id": field_id, "name": "N", "type": "text"}],
                },
            },
        })
    };
    let ok = Layer::from_wire(&wire("ten_duong", "ready")).expect("ready layer");
    assert_eq!((ok.native, ok.family.as_str()), (9210, "Polygon"));
    assert_eq!(ok.wgs84_bounds(), [102.14, 8.33, 109.47, 23.4]);
    for field_id in ["a<b", "1abc", "a b", "x\"y", ""] {
        assert!(
            Layer::from_wire(&wire(field_id, "ready")).is_none(),
            "{field_id}"
        );
    }
    assert!(Layer::from_wire(&wire("name", "pending")).is_none());
    assert!(is_field_id("A_1") && !is_field_id(&"a".repeat(65)));
}

#[test]
fn bbox_must_be_in_the_output_or_native_crs() {
    let l = layer(9210, "L");
    let lat_lon = Some(([20.0, 105.0, 21.0, 106.0], Crs::Epsg(4326)));
    let w = window(&l, Crs::Epsg(4326), lat_lon, 0, 10)
        .ok()
        .expect("output crs");
    assert_eq!(
        (w.bbox, w.bbox_native),
        (Some([105.0, 20.0, 106.0, 21.0]), false)
    );
    let w = window(&l, Crs::Crs84, lat_lon, 5, 10)
        .ok()
        .expect("same code");
    assert_eq!(
        (w.bbox, w.offset, w.limit),
        (Some([105.0, 20.0, 106.0, 21.0]), 5, 10)
    );
    let native = Some((
        [500_000.0, 2_200_000.0, 510_000.0, 2_210_000.0],
        Crs::Epsg(9210),
    ));
    let w = window(&l, Crs::Crs84, native, 0, 10)
        .ok()
        .expect("native crs");
    assert!(w.bbox_native);
    let other = Some(([0.0, 0.0, 1.0, 1.0], Crs::Epsg(3857)));
    assert_eq!(
        bad_code(window(&l, Crs::Crs84, other, 0, 10)),
        "InvalidParameterValue"
    );
}

#[test]
fn features_items_query_bounds() {
    let l = layer(9210, "L");
    let q = ItemsQuery::parse(&params(""), &l).ok().expect("defaults");
    assert_eq!(
        (q.crs, q.limit, q.offset, q.bbox),
        (Crs::Crs84, 100, 0, None)
    );
    let q = ItemsQuery::parse(&params("limit=5000&offset=1000000"), &l)
        .ok()
        .expect("clamped");
    assert_eq!((q.limit, q.offset), (MAX_PAGE, MAX_OFFSET));
    let q = ItemsQuery::parse(
        &params("crs=http%3A%2F%2Fwww.opengis.net%2Fdef%2Fcrs%2FEPSG%2F0%2F9210&bbox=1,2,3,4"),
        &l,
    )
    .ok()
    .expect("native crs");
    assert_eq!(
        (q.crs, q.bbox),
        (Crs::Epsg(9210), Some(([1.0, 2.0, 3.0, 4.0], Crs::Crs84)))
    );
    for query in [
        "limit=0",
        "limit=-1",
        "limit=abc",
        "offset=-1",
        "offset=1000001",
        "crs=EPSG:3857",
        "crs=nonsense",
        "bbox=1,2,3",
        "bbox=1,2,3,4,EPSG:4326",
        "bbox-crs=nonsense&bbox=1,2,3,4",
        // Unimplemented options are refused, never silently ignored.
        "filter=name%3D'x'",
        "datetime=2024-01-01T00:00:00Z",
        "properties=name",
        "limit=5&sortby=name",
    ] {
        assert_eq!(
            bad_code(ItemsQuery::parse(&params(query), &l)),
            "InvalidParameterValue",
            "{query}"
        );
    }
    assert!(ItemsQuery::parse(&params("f=json&bbox-crs=CRS:84"), &l).is_ok());
}

#[test]
fn next_links_never_point_past_the_offset_bound() {
    assert_eq!(next_offset(true, 0, 100), Some(100));
    assert_eq!(next_offset(true, MAX_OFFSET - 100, 100), Some(MAX_OFFSET));
    assert_eq!(next_offset(true, MAX_OFFSET - 10, 100), None);
    assert_eq!(next_offset(true, MAX_OFFSET, 1), None);
    assert_eq!(next_offset(false, 0, 100), None);
}

#[test]
fn wfs_get_feature_query_bounds_and_unsupported_options() {
    let l = layer(9210, "L");
    let name = format!("ovg:{}", l.name());
    let q = FeatureQuery::parse(&params(&format!("TYPENAMES={name}")))
        .ok()
        .expect("defaults");
    assert_eq!(
        (q.layer, q.crs, q.count, q.start),
        (l.id, Crs::Epsg(4326), MAX_PAGE, 0)
    );
    assert!(!q.json && !q.hits && q.bbox.is_none());
    let q = FeatureQuery::parse(&params(&format!(
        "typeName={name}&count=5000&startIndex=20&srsName=urn:ogc:def:crs:EPSG::9210\
         &bbox=20,105,21,106,urn:ogc:def:crs:EPSG::4326&outputFormat=application%2Fjson\
         &resultType=hits"
    )))
    .ok()
    .expect("full query");
    assert_eq!((q.count, q.start, q.crs), (MAX_PAGE, 20, Crs::Epsg(9210)));
    assert_eq!(q.bbox, Some(([20.0, 105.0, 21.0, 106.0], Crs::Epsg(4326))));
    assert!(q.json && q.hits);
    let q = FeatureQuery::parse(&params(&format!("TYPENAMES={name}&BBOX=1,2,3,4")))
        .ok()
        .expect("bbox in SRSNAME");
    assert_eq!(q.bbox, Some(([1.0, 2.0, 3.0, 4.0], Crs::Epsg(4326))));
    let gml = FeatureQuery::parse(&params(&format!(
        "TYPENAMES={name}&OUTPUTFORMAT=application/gml+xml;%20version=3.2"
    )));
    assert!(gml.is_ok_and(|q| !q.json));
    for (query, code) in [
        (format!("TYPENAMES={name}&FILTER=x"), "OptionNotSupported"),
        (
            format!("TYPENAMES={name}&RESOURCEID=a"),
            "OptionNotSupported",
        ),
        (format!("TYPENAMES={name}&SORTBY=a"), "OptionNotSupported"),
        (String::new(), "MissingParameterValue"),
        (
            format!("TYPENAMES={name},ovg:layer_00000000000000000000000000000001"),
            "InvalidParameterValue",
        ),
        ("TYPENAMES=roads".to_owned(), "InvalidParameterValue"),
        (format!("TYPENAMES={name}&COUNT=0"), "InvalidParameterValue"),
        (
            format!("TYPENAMES={name}&STARTINDEX=1000001"),
            "InvalidParameterValue",
        ),
        (
            format!("TYPENAMES={name}&SRSNAME=foo"),
            "InvalidParameterValue",
        ),
        (
            format!("TYPENAMES={name}&BBOX=1,2,3,4,foo"),
            "InvalidParameterValue",
        ),
        (
            format!("TYPENAMES={name}&OUTPUTFORMAT=text/xml;%20subtype=gml/3.1.1"),
            "InvalidParameterValue",
        ),
        (
            format!("TYPENAMES={name}&RESULTTYPE=count"),
            "InvalidParameterValue",
        ),
    ] {
        assert_eq!(
            bad_code(FeatureQuery::parse(&params(&query))),
            code,
            "{query}"
        );
    }
}

#[test]
fn kvp_service_version_and_request_checks() {
    assert_eq!(
        kvp_request(
            &params("service=wfs&request=GetCapabilities"),
            "WFS",
            &["2.0.0"]
        )
        .ok()
        .as_deref(),
        Some("getcapabilities")
    );
    for (query, code) in [
        ("SERVICE=WMS&REQUEST=GetFeature", "InvalidParameterValue"),
        ("SERVICE=WFS", "MissingParameterValue"),
        (
            "SERVICE=WFS&REQUEST=GetFeature&VERSION=1.1.0",
            "InvalidParameterValue",
        ),
        (
            "SERVICE=WFS&REQUEST=GetCapabilities&ACCEPTVERSIONS=1.1.0,1.0.0",
            "VersionNegotiationFailed",
        ),
    ] {
        assert_eq!(
            bad_code(kvp_request(&params(query), "WFS", &["2.0.0"])),
            code,
            "{query}"
        );
    }
}

#[test]
fn wfs_capabilities_are_well_formed_and_escape_titles() {
    let l = layer(9210, HOSTILE);
    let text = wfs::capabilities("https://gis.example/ogc/wfs?a=1&b&", &[l]);
    let doc = Document::parse(&text).expect("well-formed capabilities");
    let root = doc.root_element();
    assert!(root.has_tag_name((WFS_NS, "WFS_Capabilities")));
    assert_eq!(root.attribute("version"), Some("2.0.0"));
    let feature = find(&doc, WFS_NS, "FeatureType");
    let child = |name: &str| {
        feature
            .children()
            .find(|n| n.has_tag_name((WFS_NS, name)))
            .and_then(|n| n.text())
            .map(str::to_owned)
    };
    assert_eq!(child("Name"), Some(format!("ovg:{}", layer(1, "").name())));
    assert_eq!(child("Title").as_deref(), Some("Đường <b>&amp;\"'</b>]]>"));
    assert_eq!(
        child("DefaultCRS").as_deref(),
        Some("urn:ogc:def:crs:EPSG::4326")
    );
    assert_eq!(
        child("OtherCRS").as_deref(),
        Some("urn:ogc:def:crs:EPSG::9210")
    );
    let get = find(&doc, OWS_NS, "Get");
    assert_eq!(
        get.attribute((XLINK_NS, "href")),
        Some("https://gis.example/ogc/wfs?a=1&b&")
    );
    let paging = doc
        .descendants()
        .find(|n| {
            n.has_tag_name((OWS_NS, "Constraint"))
                && n.attribute("name") == Some("ImplementsResultPaging")
        })
        .expect("paging constraint");
    assert!(paging.descendants().any(|n| n.text() == Some("TRUE")));
    assert_eq!(
        find(&doc, OWS_NS, "LowerCorner").text(),
        Some("102.14 8.33")
    );
}

#[test]
fn wfs_schema_maps_field_types_and_geometry() {
    let mut l = layer(4326, "L");
    l.family = "LineString".to_owned();
    let text = wfs::describe(&[l]);
    let doc = Document::parse(&text).expect("well-formed schema");
    assert!(doc.root_element().has_tag_name((XSD_NS, "schema")));
    assert_eq!(
        doc.root_element().attribute("targetNamespace"),
        Some(wfs::NAMESPACE)
    );
    let types: Vec<(String, String)> = doc
        .descendants()
        .filter(|n| n.has_tag_name((XSD_NS, "element")) && n.attribute("minOccurs") == Some("0"))
        .map(|n| {
            (
                n.attribute("name").unwrap().to_owned(),
                n.attribute("type").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        types,
        [
            (wfs::GEOMETRY.to_owned(), "gml:CurvePropertyType".to_owned()),
            ("name".to_owned(), "xsd:string".to_owned()),
            ("pop".to_owned(), "xsd:long".to_owned()),
        ]
    );
    assert!(doc
        .descendants()
        .any(|n| n.attribute("substitutionGroup") == Some("gml:AbstractFeature")));
}

#[test]
fn wfs_gml_puts_latitude_first_for_epsg_4326_and_escapes_values() {
    let l = layer(4326, "L");
    let rows = [json!({
        "feature_id": "f 1",
        "geometry": {"type": "Point", "coordinates": [105.5, 21.25]},
        "attributes": {"name": HOSTILE, "pop": 12},
    })];
    let next = "https://gis.example/ogc/wfs?STARTINDEX=1&a=1&b";
    let text = wfs::feature_collection(
        &l,
        &rows,
        Crs::Epsg(4326),
        Some(next),
        "2026-12-05T00:00:00Z",
    );
    let doc = Document::parse(&text).expect("well-formed GML");
    let root = doc.root_element();
    assert!(root.has_tag_name((WFS_NS, "FeatureCollection")));
    assert_eq!(root.attribute("numberReturned"), Some("1"));
    assert_eq!(root.attribute("next"), Some(next));
    assert_eq!(find(&doc, GML_NS, "pos").text(), Some("21.25 105.5"));
    let point = find(&doc, GML_NS, "Point");
    assert_eq!(
        point.attribute("srsName"),
        Some("urn:ogc:def:crs:EPSG::4326")
    );
    let feature = find(&doc, wfs::NAMESPACE, &l.name());
    assert_eq!(
        feature.attribute((GML_NS, "id")),
        Some(format!("{}.f_1", l.name()).as_str())
    );
    assert_eq!(
        find(&doc, wfs::NAMESPACE, "name").text(),
        Some("Đường <b>&amp;\"'</b>]]>")
    );
    assert_eq!(find(&doc, wfs::NAMESPACE, "pop").text(), Some("12"));

    let polygon = [json!({
        "feature_id": "p",
        "geometry": {"type": "Polygon", "coordinates": [
            [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]],
            [[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 1.0]],
        ]},
        "attributes": {"name": null, "pop": null},
    })];
    let text = wfs::feature_collection(&l, &polygon, Crs::Crs84, None, "t");
    let doc = Document::parse(&text).expect("well-formed polygon");
    assert_eq!(
        find(&doc, GML_NS, "exterior")
            .descendants()
            .find(|n| n.has_tag_name((GML_NS, "posList")))
            .and_then(|n| n.text()),
        Some("0 0 10 0 10 10 0 0")
    );
    assert!(doc
        .descendants()
        .any(|n| n.has_tag_name((GML_NS, "interior"))));
    assert!(!doc
        .descendants()
        .any(|n| n.has_tag_name((wfs::NAMESPACE, "name"))));
    assert_eq!(doc.root_element().attribute("next"), None);
    let ids: Vec<&str> = doc
        .descendants()
        .filter_map(|n| n.attribute((GML_NS, "id")))
        .collect();
    let unique: std::collections::BTreeSet<&&str> = ids.iter().collect();
    assert_eq!(ids.len(), unique.len(), "gml:id values are unique");
}

#[test]
fn exception_reports_are_well_formed_and_escaped() {
    let doc_text = wfs::exception("InvalidParameterValue", "bad <x> & \"y\"");
    let doc = Document::parse(&doc_text).expect("ows exception");
    assert_eq!(
        find(&doc, OWS_NS, "ExceptionText").text(),
        Some("bad <x> & \"y\"")
    );
    let doc_text = wms::exception("LayerNotDefined", "<script>");
    let doc = Document::parse(&doc_text).expect("wms exception");
    let exception = find(&doc, "http://www.opengis.net/ogc", "ServiceException");
    assert_eq!(
        (exception.attribute("code"), exception.text()),
        (Some("LayerNotDefined"), Some("<script>"))
    );
}

#[test]
fn wms_capabilities_are_well_formed_with_limits_and_crs() {
    let layers = [layer(9210, HOSTILE), layer(4326, "WGS")];
    let text = wms::capabilities("https://gis.example/ogc/wms?", &layers);
    let doc = Document::parse(&text).expect("well-formed capabilities");
    let root = doc.root_element();
    assert!(root.has_tag_name((WMS_NS, "WMS_Capabilities")));
    assert_eq!(root.attribute("version"), Some("1.3.0"));
    assert_eq!(find(&doc, WMS_NS, "MaxWidth").text(), Some("2048"));
    assert_eq!(find(&doc, WMS_NS, "LayerLimit").text(), Some("10"));
    let named: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name((WMS_NS, "Layer")) && n.attribute("queryable") == Some("1"))
        .collect();
    assert_eq!(named.len(), 2);
    let title = named[0]
        .children()
        .find(|n| n.has_tag_name((WMS_NS, "Title")))
        .and_then(|n| n.text());
    assert_eq!(title, Some("Đường <b>&amp;\"'</b>]]>"));
    let crs: Vec<_> = named[0]
        .children()
        .filter(|n| n.has_tag_name((WMS_NS, "CRS")))
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(crs, ["EPSG:9210"]);
    let root_crs: Vec<_> = doc
        .descendants()
        .find(|n| n.has_tag_name((WMS_NS, "Layer")))
        .unwrap()
        .children()
        .filter(|n| n.has_tag_name((WMS_NS, "CRS")))
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(root_crs, ["CRS:84", "EPSG:4326"]);
    let formats: Vec<_> = find(&doc, WMS_NS, "GetFeatureInfo")
        .children()
        .filter(|n| n.has_tag_name((WMS_NS, "Format")))
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(formats, ["application/json", "text/plain"]);
}

#[test]
fn wms_get_map_query_bounds_and_axis_order() {
    let name = layer(4326, "L").name();
    let base = format!("LAYERS={name}&STYLES=&WIDTH=256&HEIGHT=128&FORMAT=image/png");
    let q = MapQuery::parse(
        &params(&format!("{base}&CRS=EPSG:4326&BBOX=20,105,21,106")),
        true,
    )
    .ok()
    .expect("lat/lon");
    assert_eq!(q.bbox, [105.0, 20.0, 106.0, 21.0]);
    assert_eq!((q.width, q.height, q.transparent), (256, 128, false));
    let q = MapQuery::parse(
        &params(&format!(
            "{base}&CRS=CRS:84&BBOX=105,20,106,21&TRANSPARENT=true"
        )),
        true,
    )
    .ok()
    .expect("lon/lat");
    assert_eq!((q.bbox, q.transparent), ([105.0, 20.0, 106.0, 21.0], true));
    let eleven = vec![name.clone(); wms::MAX_LAYERS + 1].join(",");
    // Each case sets every parameter once (the first occurrence of a name wins).
    let map = "CRS=CRS:84&BBOX=105,20,106,21";
    let size = "WIDTH=1&HEIGHT=1";
    for (query, code) in [
        (
            format!("LAYERS={name}&{map}&WIDTH=2049&HEIGHT=1"),
            "InvalidParameterValue",
        ),
        (
            format!("LAYERS={name}&{map}&WIDTH=0&HEIGHT=10"),
            "InvalidParameterValue",
        ),
        (
            format!("LAYERS={eleven}&{map}&{size}"),
            "InvalidParameterValue",
        ),
        (format!("LAYERS=&{map}&{size}"), "MissingParameterValue"),
        (format!("LAYERS=roads&{map}&{size}"), "LayerNotDefined"),
        (
            format!("LAYERS={name}&CRS=EPSG:nope&BBOX=1,2,3,4&{size}"),
            "InvalidCRS",
        ),
        (
            format!("LAYERS={name}&BBOX=1,2,3,4&{size}"),
            "MissingParameterValue",
        ),
        (
            format!("LAYERS={name}&CRS=CRS:84&BBOX=3,2,1,4&{size}"),
            "InvalidParameterValue",
        ),
        (
            format!("LAYERS={name}&{map}&{size}&FORMAT=image/jpeg"),
            "InvalidFormat",
        ),
        (
            format!("LAYERS={name}&{map}&{size}&STYLES=fancy"),
            "StyleNotDefined",
        ),
        (
            format!("LAYERS={name}&{map}&{size}&TRANSPARENT=maybe"),
            "InvalidParameterValue",
        ),
    ] {
        assert_eq!(
            bad_code(MapQuery::parse(&params(&query), true)),
            code,
            "{query}"
        );
    }
}

#[test]
fn wms_feature_info_picks_around_the_pixel_centre() {
    let name = layer(4326, "L").name();
    let base = format!(
        "LAYERS={name}&QUERY_LAYERS={name}&CRS=CRS:84&BBOX=0,0,100,100&WIDTH=100&HEIGHT=100"
    );
    let q = InfoQuery::parse(&params(&format!(
        "{base}&I=10&J=20&FEATURE_COUNT=500&INFO_FORMAT=text/plain"
    )))
    .ok()
    .expect("info");
    assert_eq!((q.i, q.j, q.count, q.json), (10, 20, 50, false));
    assert_eq!(q.pick_box(), [5.5, 74.5, 15.5, 84.5]);
    let stranger = format!("layer_{}", Uuid::from_u128(1).simple());
    for (query, code) in [
        (format!("{base}&I=100&J=0"), "InvalidPoint"),
        (format!("{base}&J=0"), "InvalidPoint"),
        (format!("{base}&I=0&J=0&INFO_FORMAT=text/html"), "InvalidFormat"),
        (format!("{base}&I=0&J=0&FEATURE_COUNT=0"), "InvalidParameterValue"),
        (
            format!("LAYERS={name}&QUERY_LAYERS={stranger}&CRS=CRS:84&BBOX=0,0,1,1&WIDTH=1&HEIGHT=1&I=0&J=0"),
            "LayerNotDefined",
        ),
    ] {
        assert_eq!(bad_code(InfoQuery::parse(&params(&query))), code, "{query}");
    }
}

/// `(tag, data)` of every PNG chunk.
fn png_chunks(png: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut chunks = Vec::new();
    let mut at = 8;
    while at < png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let tag: [u8; 4] = png[at + 4..at + 8].try_into().unwrap();
        chunks.push((tag, png[at + 8..at + 8 + length].to_vec()));
        at += 12 + length;
    }
    chunks
}

#[test]
fn wms_png_draws_styled_features_and_keys_out_the_background() {
    let square = json!({
        "geometry": {"type": "Polygon", "coordinates": [[[0.0, 0.0], [5.0, 0.0], [5.0, 5.0], [0.0, 5.0], [0.0, 0.0]]]},
        "attributes": {"kind": "a"},
    });
    let style = json!({"mode": "single", "style_spec": {"fill_color": "#ff0000", "stroke_color": "#ff0000"}});
    let layers = [(Some(style), vec![square])];
    let png =
        crate::cartography::renderer::render_wms_png(10, 10, [0.0, 0.0, 10.0, 10.0], &layers, true)
            .expect("rendered");
    let chunks = png_chunks(&png);
    let ihdr = &chunks[0].1;
    assert_eq!(&chunks[0].0, b"IHDR");
    assert_eq!(
        (&ihdr[0..4], &ihdr[4..8]),
        (&10_u32.to_be_bytes()[..], &10_u32.to_be_bytes()[..])
    );
    assert!(chunks
        .iter()
        .any(|(tag, data)| tag == b"tRNS" && data == &[0, 255, 0, 255, 0, 255]));
    let idat: Vec<u8> = chunks
        .iter()
        .filter(|(t, _)| t == b"IDAT")
        .flat_map(|(_, d)| d.clone())
        .collect();
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).expect("zlib");
    let pixel = |x: usize, y: usize| &raw[y * (10 * 3 + 1) + 1 + x * 3..][..3];
    // Map y grows north: the square fills the bottom-left quarter.
    assert_ne!(pixel(2, 7), [255, 255, 255]);
    assert_eq!(pixel(8, 2), [255, 255, 255]);
    let opaque =
        crate::cartography::renderer::render_wms_png(4, 4, [0.0, 0.0, 1.0, 1.0], &[], false)
            .expect("empty map");
    assert!(!png_chunks(&opaque).iter().any(|(tag, _)| tag == b"tRNS"));
}

async fn status(method: &str, uri: &str, bearer: Option<&str>) -> StatusCode {
    let app = crate::build_router(
        crate::AppState::new(crate::AppConfig::default(), None).expect("state"),
    );
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = bearer {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    app.oneshot(request.body(Body::empty()).expect("request"))
        .await
        .expect("response")
        .status()
}

#[tokio::test]
async fn every_ogc_route_requires_a_credential_before_anything_else() {
    let base = format!(
        "/api/v1/organizations/{}/projects/{}/ogc",
        Uuid::from_u128(1),
        Uuid::from_u128(2)
    );
    let collection = Uuid::from_u128(3);
    let routes = [
        "/features".to_owned(),
        "/features/conformance".to_owned(),
        "/features/api".to_owned(),
        "/features/collections".to_owned(),
        format!("/features/collections/{collection}"),
        format!("/features/collections/{collection}/items?limit=999999"),
        format!("/features/collections/{collection}/items/f1"),
        "/wfs?SERVICE=WFS&REQUEST=GetCapabilities".to_owned(),
        "/wms?SERVICE=WMS&REQUEST=GetMap&WIDTH=99999".to_owned(),
        "/publications".to_owned(),
    ];
    for route in &routes {
        let uri = format!("{base}{route}");
        assert_eq!(
            status("GET", &uri, None).await,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
    }
    let put = format!("{base}/publications/{collection}");
    assert_eq!(status("PUT", &put, None).await, StatusCode::UNAUTHORIZED);
    // A machine credential never manages publication.
    assert_eq!(
        status("PUT", &put, Some("ovgsvc_x")).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status("GET", &format!("{base}/publications"), Some("ovgsvc_x")).await,
        StatusCode::UNAUTHORIZED
    );
    // With a credential the request reaches the canonical read path (no database here).
    for route in &routes[..9] {
        let header = format!("{base}{route}");
        assert_eq!(
            status("GET", &header, Some("ovgsvc_x")).await,
            StatusCode::SERVICE_UNAVAILABLE,
            "{header}"
        );
        let separator = if route.contains('?') { '&' } else { '?' };
        // A token in the URL is refused before any read, with or without a header.
        let query = format!("{base}{route}{separator}access_token=ovgsvc_x");
        for bearer in [None, Some("ovgsvc_x")] {
            assert_eq!(
                status("GET", &query, bearer).await,
                StatusCode::BAD_REQUEST,
                "{query}"
            );
        }
    }
    let not_uuid = "/api/v1/organizations/x/projects/y/ogc/features";
    assert_eq!(
        status("GET", not_uuid, Some("ovgsvc_x")).await,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_url_token_is_refused_whatever_the_authorization_header() {
    let base = format!(
        "/api/v1/organizations/{}/projects/{}/ogc/features",
        Uuid::from_u128(1),
        Uuid::from_u128(2)
    );
    let basic = |uri: String| {
        Request::builder()
            .uri(uri)
            .header("authorization", "Basic x")
            .body(Body::empty())
            .expect("request")
    };
    let app = crate::build_router(
        crate::AppState::new(crate::AppConfig::default(), None).expect("state"),
    );
    // A proxy's or QGIS's Basic header: the URL token is refused (also in another case),
    // never used as a credential.
    for query in ["access_token=ovgsvc_x", "ACCESS_TOKEN=ovgsvc_x"] {
        let with_token = app
            .clone()
            .oneshot(basic(format!("{base}?{query}")))
            .await
            .expect("response");
        assert_eq!(with_token.status(), StatusCode::BAD_REQUEST, "{query}");
    }
    let without = app.oneshot(basic(base)).await.expect("response");
    assert_eq!(without.status(), StatusCode::UNAUTHORIZED);
}
