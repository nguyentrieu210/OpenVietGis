use super::*;
use std::collections::BTreeMap;

pub(crate) fn profile_for(protocol: Protocol, crs: i64, bbox: BBox) -> Profile {
    Profile {
        endpoint: "https://provider.example.org/wms".into(),
        protocol,
        layer: "fixtures:parcels".into(),
        crs,
        bbox,
        attribution: PyStr {
            s: "Controlled fixture".into(),
            lone: false,
        },
        license_text: PyStr {
            s: "CC-BY-4.0".into(),
            lone: false,
        },
        tile: None,
        cog: None,
    }
}

const HOST: &str = "provider.example.org";

fn context(endpoint: &str, protocol: &str, crs: i64) -> Value {
    let id = "8a5f1f5e-1d1e-4d55-9f3e-111111111111";
    json!({
        "connection": {
            "id": id, "organization_id": id, "project_id": id, "allowlist_id": id,
            "name": "fixture", "protocol": protocol, "endpoint_url": endpoint,
            "layer_identifier": "fixtures:parcels", "attribution": "Controlled fixture",
            "license_text": "CC-BY-4.0", "crs_codes": [crs], "capabilities": {},
            "read_only": true, "cache_generation": 1, "lifecycle": "active",
            "created_by_actor_id": id, "created_at": "2026-12-02T10:00:00.123456+00:00",
            "updated_at": "2026-12-02T10:00:00+00:00"
        },
        "allowlist": {
            "id": id, "organization_id": id, "hostname": HOST, "allowed_schemes": ["https"],
            "allowed_ports": [443], "secret_ref_name": null, "enabled": true,
            "created_by_actor_id": id, "created_at": "2026-12-02T10:00:00+00:00"
        }
    })
}

fn profiles(endpoint: &str, protocol: &str, crs: i64, bbox: [f64; 4], extra: Value) -> String {
    let mut entry = json!({
        "endpoint": endpoint, "protocol": protocol, "layer": "fixtures:parcels", "crs": crs,
        "bbox": bbox, "attribution": "Controlled fixture", "license_text": "CC-BY-4.0"
    });
    if let (Value::Object(e), Value::Object(x)) = (&mut entry, extra) {
        e.extend(x);
    }
    json!([entry]).to_string()
}

const WMS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<WMT_MS_Capabilities version="1.1.1">
 <Capability><Request><GetMap><Format>image/png</Format></GetMap></Request>
 <Layer><SRS>EPSG:4326</SRS>
 <BoundingBox SRS="EPSG:4326" minx="105" miny="20" maxx="107" maxy="22"/>
 <Layer><Name>fixtures:parcels</Name></Layer>
 </Layer></Capability></WMT_MS_Capabilities>"#;

const WFS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<WFS_Capabilities version="1.0.0" xmlns="http://www.opengis.net/wfs">
 <Capability><Request><GetFeature><ResultFormat><JSON/></ResultFormat></GetFeature>
 </Request></Capability>
 <FeatureTypeList><Operations><Query/></Operations><FeatureType>
 <Name>fixtures:parcels</Name><SRS>EPSG:4326</SRS>
 <LatLongBoundingBox minx="105" miny="20" maxx="107" maxy="22"/>
 </FeatureType></FeatureTypeList></WFS_Capabilities>"#;

const BBOX: [f64; 4] = [105.5, 20.5, 106.5, 21.5];

fn rgba_png() -> Vec<u8> {
    let rgba: Vec<u8> = (0..256 * 256)
        .flat_map(|i| [11, 22, (i % 251) as u8, 255])
        .collect();
    png::encode_rgba(256, 256, &rgba)
}

struct Fixture {
    responses: BTreeMap<String, Vec<u8>>,
    calls: Vec<String>,
}

impl Fixture {
    fn new(pairs: &[(&str, Vec<u8>)]) -> Self {
        Self {
            responses: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            calls: Vec::new(),
        }
    }
    fn fetch(&mut self, url: &str, _: Media, limit: usize) -> Result<Vec<u8>, Fail> {
        self.calls.push(url.to_owned());
        let key = url
            .split_once("REQUEST=")
            .map_or("ENDPOINT", |(_, r)| r.split('&').next().unwrap_or(""));
        match self.responses.get(key) {
            Some(body) if body.len() <= limit => Ok(body.clone()),
            _ => Err(unavailable()),
        }
    }
}

fn run(
    context: &Value,
    viewport: Option<&Value>,
    env: &str,
    fixture: &mut Fixture,
) -> Result<Value, Fail> {
    let mut fetch = |u: &str, m, l| fixture.fetch(u, m, l);
    let mut range = |_: &str, _, _, _: Option<&str>, _, _| -> Result<RangeResponse, Fail> {
        Err(unavailable())
    };
    prove_with(context, viewport, env, &mut fetch, &mut range)
}

fn status(result: &Result<Value, Fail>) -> (u16, String) {
    match result {
        Err(Fail::Domain(s, body)) => (s.as_u16(), body["code"].as_str().unwrap_or("").to_owned()),
        Ok(_) => (200, String::new()),
    }
}

#[test]
fn wms_preview_end_to_end_with_exact_request_urls() {
    let endpoint = format!("https://{HOST}/wms");
    let env = profiles(&endpoint, "wms", 4326, BBOX, json!({}));
    let mut fixture = Fixture::new(&[("GetCapabilities", WMS_XML.into()), ("GetMap", rgba_png())]);
    let out = run(&context(&endpoint, "wms", 4326), None, &env, &mut fixture).unwrap();
    assert_eq!(out["availability"], "available");
    assert_eq!(out["capabilities"]["render"], true);
    assert_eq!(out["bbox"], json!([105.5, 20.5, 106.5, 21.5]));
    assert_eq!(
        (out["width"].as_u64(), out["height"].as_u64()),
        (Some(256), Some(256))
    );
    assert_eq!(fixture.calls, [
        format!("{endpoint}?SERVICE=WMS&VERSION=1.1.1&REQUEST=GetCapabilities"),
        format!("{endpoint}?SERVICE=WMS&VERSION=1.1.1&REQUEST=GetMap&LAYERS=fixtures%3Aparcels&STYLES=&SRS=EPSG%3A4326&BBOX=105.5%2C20.5%2C106.5%2C21.5&WIDTH=256&HEIGHT=256&FORMAT=image%2Fpng&TRANSPARENT=TRUE"),
    ]);
}

#[test]
fn wms_rejects_wrong_layer_crs_bbox_and_xml() {
    let endpoint = format!("https://{HOST}/wms");
    let env = profiles(&endpoint, "wms", 4326, BBOX, json!({}));
    for xml in [
        WMS_XML.replace("fixtures:parcels", "other"),
        WMS_XML.replace("<SRS>EPSG:4326</SRS>", "<SRS>EPSG:3857</SRS>"),
        WMS_XML.replace("maxx=\"107\"", "maxx=\"106\""),
        WMS_XML.replace("1.1.1", "1.3.0"),
        WMS_XML.replace("<Format>image/png</Format>", "<Format>image/jpeg</Format>"),
        WMS_XML.replace(
            "<Layer><Name>",
            "<Layer><Name>fixtures:parcels</Name></Layer><Layer><Name>",
        ),
        WMS_XML.replace(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<!DOCTYPE x [<!ENTITY a 'b'>]>",
        ),
        WMS_XML.replace("minx=\"105\"", "minx=\"nan\""),
    ] {
        let mut fixture = Fixture::new(&[("GetCapabilities", xml.into()), ("GetMap", rgba_png())]);
        let result = run(&context(&endpoint, "wms", 4326), None, &env, &mut fixture);
        assert_eq!(status(&result), (502, "PROVIDER_UNAVAILABLE".into()));
        assert_eq!(fixture.calls.len(), 1, "GetMap must not be requested");
    }
}

fn features(body: &str) -> Result<Value, Fail> {
    let endpoint = format!("https://{HOST}/wfs");
    let env = profiles(&endpoint, "wfs_ogc_features", 4326, BBOX, json!({}));
    let mut fixture = Fixture::new(&[
        ("GetCapabilities", WFS_XML.into()),
        ("GetFeature", body.into()),
    ]);
    run(
        &context(&endpoint, "wfs_ogc_features", 4326),
        None,
        &env,
        &mut fixture,
    )
}

fn collection(extra: &str, feature: &str) -> String {
    format!(r#"{{"type":"FeatureCollection"{extra},"features":[{feature}]}}"#)
}

const POINT: &str = r#"{"type":"Feature","id":"p1","geometry":{"type":"Point","coordinates":[106.25,21.125]},"properties":{"plot":"synthetic only","size":123}}"#;

#[test]
fn wfs_feature_collection_semantics() {
    let out = features(&collection(r#","numberReturned":1"#, POINT)).unwrap();
    assert_eq!(out["capabilities"]["query"], true);
    assert_eq!(
        out["feature_collection"]["features"][0]["properties"]["size"],
        123
    );
    assert_eq!(out["feature_result"]["coverage"], "unknown");
    let partial = features(&collection(
        r#","numberMatched":5,"totalFeatures":5"#,
        POINT,
    ))
    .unwrap();
    assert_eq!(partial["feature_result"]["coverage"], "partial");
    assert_eq!(partial["feature_result"]["provider_reported_matched"], 5);
    let complete = features(&collection(
        r#","numberMatched":"unknown","totalFeatures":1"#,
        POINT,
    ))
    .unwrap();
    assert_eq!(
        complete["feature_result"]["coverage"],
        "provider_reported_complete"
    );
    let polygon = r#"{"type":"Feature","geometry":{"type":"Polygon","coordinates":[[[106,21],[106.1,21],[106.1,21.1],[106.0,21.0]]]},"properties":{}}"#;
    assert!(
        features(&collection("", polygon)).is_ok(),
        "int/float ring closure is Python-equal"
    );
}

#[test]
fn wfs_rejects_untrusted_geojson() {
    let bad = [
        collection(r#","numberReturned":2"#, POINT),
        collection(r#","numberMatched":1,"totalFeatures":2"#, POINT),
        collection(r#","numberMatched":0"#, POINT),
        collection(r#","crs":{}"#, POINT),
        collection("", &POINT.replace("106.25", "107.25")),
        collection("", &POINT.replace("123", "NaN")),
        collection("", &POINT.replace("123", "1e400")),
        collection("", &POINT.replace("123", "9007199254740992")),
        collection(
            "",
            &POINT.replace("\"size\":123", "\"size\":123,\"size\":1"),
        ),
        collection("", &POINT.replace("123", "[1]")),
        collection("", &POINT.replace("\"p1\"", "true")),
        collection("", &POINT.replace("synthetic only", "\\ud800")),
        collection("", &POINT.replace("[106.25,21.125]", "[106.25,21.125,0]")),
        collection("", &POINT.replace("Point", "GeometryCollection")),
        format!("\u{feff}{}", collection("", POINT)),
        "[]".into(),
    ];
    for body in bad {
        assert_eq!(
            status(&features(&body)),
            (502, "PROVIDER_UNAVAILABLE".into()),
            "{body}"
        );
    }
    let many = vec![POINT; 101].join(",");
    assert!(features(&collection("", &many)).is_err());
}

#[test]
fn approval_errors_match_reference_codes_and_messages() {
    let endpoint = format!("https://{HOST}/wms");
    let env = profiles(&endpoint, "wms", 4326, BBOX, json!({}));
    let check = |ctx: Value, env: &str| {
        let mut fixture = Fixture::new(&[]);
        match run(&ctx, None, env, &mut fixture) {
            Err(Fail::Domain(s, body)) => (s.as_u16(), body),
            other => panic!("{:?}", other.map(|_| ())),
        }
    };
    let mut revoked = context(&endpoint, "wms", 4326);
    revoked["connection"]["lifecycle"] = json!("revoked");
    assert_eq!(check(revoked, &env).1["details"]["availability"], "revoked");
    let mut secret = context(&endpoint, "wms", 4326);
    secret["allowlist"]["secret_ref_name"] = json!("credentialed");
    assert_eq!(
        check(secret, &env).1["message"],
        "credentialed provider is unsupported"
    );
    let mut wrong_host = context(&endpoint, "wms", 4326);
    wrong_host["allowlist"]["hostname"] = json!("other.example.org");
    assert_eq!(
        check(wrong_host, &env),
        (
            403,
            json!({"code": "HOST_NOT_ALLOWLISTED", "message": "host 'provider.example.org' does not match allowlisted host 'other.example.org'"})
        )
    );
    // A non-string allowlist host is reported with Python's repr of the decoded
    // container or scalar.
    for (value, repr) in [
        (json!(["a.example.org", "b"]), "['a.example.org', 'b']"),
        (
            json!({"k": [1, 2.5, null, true, false]}),
            "{'k': [1, 2.5, None, True, False]}",
        ),
        (json!([]), "[]"),
        (json!({}), "{}"),
        (json!(["it's"]), "[\"it's\"]"),
        (json!(7), "7"),
        (json!(null), "None"),
    ] {
        let mut odd_host = context(&endpoint, "wms", 4326);
        odd_host["allowlist"]["hostname"] = value;
        assert_eq!(
            check(odd_host, &env),
            (
                403,
                json!({"code": "HOST_NOT_ALLOWLISTED", "message": format!("host 'provider.example.org' does not match allowlisted host {repr}")})
            )
        );
    }
    let cases = [
        (
            "https://127.0.0.1/wms",
            403,
            "SSRF blocked non-public IP address '127.0.0.1'",
        ),
        (
            "https://metadata.google.internal/x",
            403,
            "SSRF blocked forbidden internal host 'metadata.google.internal'",
        ),
        (
            "https://intranet/x",
            403,
            "SSRF blocked single-label internal hostname",
        ),
        (
            "https://u@provider.example.org/x",
            403,
            "credentials must not be embedded in external URLs; use secret_ref_name",
        ),
        (
            "https://provider.example.org/x?token=1",
            403,
            "endpoint query strings and fragments are not supported",
        ),
        (
            "ftp://provider.example.org/x",
            422,
            "only http/https external endpoints are permitted",
        ),
        (
            "https://provider.example.org:x/x",
            422,
            "invalid endpoint URL",
        ),
        (
            "https://provider.example.org:8443/x",
            403,
            "port 8443 is not allowlisted for 'provider.example.org'",
        ),
        (
            "http://provider.example.org/x",
            403,
            "scheme 'http' is not allowlisted for 'provider.example.org'",
        ),
    ];
    for (url, code, message) in cases {
        let (s, body) = check(context(url, "wms", 4326), &env);
        assert_eq!(
            (s, body["message"].as_str().unwrap()),
            (code, message),
            "{url}"
        );
    }
    // Profile policy: fail closed on any invalid entry, exact match only.
    for env in [
        "not json".to_owned(),
        profiles(&endpoint, "wms", 4326, BBOX, json!({"tile": {}})),
        profiles(&format!("http://{HOST}/wms"), "wms", 4326, BBOX, json!({})),
        profiles(
            &endpoint,
            "wms",
            4326,
            [105.5, 20.5, 181.0, 21.5],
            json!({}),
        ),
        profiles(&endpoint, "wfs_ogc_features", 3857, BBOX, json!({})),
        profiles(&endpoint, "wms", 3857, BBOX, json!({})),
        format!("[{},{}]", &env[1..env.len() - 1], &env[1..env.len() - 1]),
        env.replace("Controlled fixture", "External Provider"),
        env.replace("\"crs\":4326", "\"crs\":4326.0"),
        env.replace("\"crs\":4326", "\"crs\":4326,\"crs\":4326"),
    ] {
        assert_eq!(
            check(context(&endpoint, "wms", 4326), &env).1["code"],
            "PROVIDER_DISABLED",
            "{env}"
        );
    }
    assert!(load_profiles(&profiles(&endpoint, "wms", 4326, BBOX, json!({}))).len() == 1);
    let mut broken = context(&endpoint, "wms", 4326);
    broken["connection"]["id"] = json!("not-a-uuid");
    assert_eq!(check(broken, &env).0, 502);
    let mut bracketed = context("https://[::1]/wms", "wms", 4326);
    bracketed["allowlist"]["hostname"] = json!("::1");
    let mut fixture = Fixture::new(&[]);
    // A valid bracketed IPv6 authority parses; its hostname then contains ':'.
    let result = run(&bracketed, None, &env, &mut fixture);
    assert_eq!(status(&result), (422, "INVALID_HOSTNAME".to_owned()));
    // CPython 3.13 `urlsplit` rejects malformed brackets before any hostname check.
    for url in [
        "https://[::1/wms",
        "https://::1]/wms",
        "https://x[::1]/wms",
        "https://[::1]x/wms",
        "https://[1.2.3.4]/wms",
        "https://[zz::1]/wms",
        "https://[::1%]/wms",
        "https://[1:2:3:4:5:6:7:8:9]/wms",
        "https://[1::2::3]/wms",
        "https://[v1.]/wms",
    ] {
        let mut bad = context(url, "wms", 4326);
        bad["allowlist"]["hostname"] = json!("::1");
        let result = run(&bad, None, &env, &mut fixture);
        assert_eq!(status(&result), (422, "INVALID_URL".to_owned()), "{url}");
    }
}

#[test]
fn python_text_helpers() {
    assert_eq!(py_float_text(" 1_0.5 "), Some(10.5));
    assert_eq!(py_float_text("\u{0661}\u{0660}\u{0665}"), Some(105.0));
    assert_eq!(py_float_text("1__0"), None);
    assert_eq!(py_int_text("+0256"), Some(256));
    assert_eq!(py_int_text("256.0"), None);
    assert_eq!(py_repr("it's"), "\"it's\"");
    assert_eq!(urlencode(&[("A B", "x:y/z~*")]), "A+B=x%3Ay%2Fz~%2A");
    assert!(public_profile("https://a.example.org/x/y.json"));
    assert!(public_profile("HTTPS://a.example.org:443/x"));
    for bad in [
        "https://a.example.org",
        "https://A.example.org/x",
        "https://a.example.org:0443/x",
        "https://a.example.org/x/../y",
        "https://a.example.org/x%2F",
        "https://a.example.org//x",
        "https://u@a.example.org/x",
        "https://a.example.org/x?",
    ] {
        assert!(!public_profile(bad), "{bad}");
    }
    assert!(strict_ipv4("010.0.0.1").is_none() && strict_ipv4("8.8.8.8").is_some());
    assert!(isclose(1.0, 1.0 + 1e-9, 1e-8, 0.0) && !isclose(f64::INFINITY, 1e308, 1.0, 1.0));
}

#[test]
fn viewport_requires_approved_cog() {
    let endpoint = format!("https://{HOST}/wms");
    let env = profiles(&endpoint, "wms", 4326, BBOX, json!({}));
    let viewport =
        json!({"crs": 4326, "bbox": [105.6, 20.6, 105.7, 20.7], "width": 16, "height": 16});
    let mut fixture = Fixture::new(&[]);
    let result = run(
        &context(&endpoint, "wms", 4326),
        Some(&viewport),
        &env,
        &mut fixture,
    );
    assert_eq!(status(&result), (403, "VIEWPORT_FORBIDDEN".into()));
}

/// Differential replay of fixtures recorded from the unmodified Python
/// reference driver (see docs/integration/spec085-rust-migration-e12-provider.md).
/// Compares the fresh native result with the pinned, independent reference.
#[test]
#[ignore = "differential harness: set OVG_E12_CASES and OVG_E12_REFERENCE"]
fn differential_replay_of_python_reference_fixtures() {
    use base64::Engine as _;
    use std::cell::RefCell;
    let b64 = |v: &Value| {
        base64::engine::general_purpose::STANDARD
            .decode(v.as_str().unwrap())
            .unwrap()
    };
    let cases: Vec<Value> = serde_json::from_str(&super::replay_compare::read_cases()).unwrap();
    assert!(!cases.is_empty(), "E12 replay requires reference fixtures");
    let mut results = Map::new();
    for case in &cases {
        let responses: BTreeMap<String, Vec<u8>> = case["responses"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), b64(v)))
            .collect();
        let object = case["range"].get("object").map(b64);
        let etags: Vec<String> = case["range"]["etags"]
            .as_array()
            .map(|a| a.iter().map(|e| e.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default();
        let calls = RefCell::new(Vec::new());
        let mut fetch = |url: &str, media: Media, limit: usize| {
            let expected = ["xml", "png", "json", "tiff"][media as usize];
            calls.borrow_mut().push(json!([url, expected, limit]));
            match responses.get(url) {
                Some(body) if body.len() <= limit => Ok(body.clone()),
                _ => Err(unavailable()),
            }
        };
        let mut range =
            |url: &str, first: u64, last: u64, etag: Option<&str>, total: Option<u64>, _: f64| {
                calls
                    .borrow_mut()
                    .push(json!(["range", url, first, last, etag, total]));
                let index = calls.borrow().iter().filter(|c| c[0] == "range").count() - 1;
                let object = object.as_ref().ok_or_else(unavailable)?;
                let end = (last + 1).min(object.len() as u64) as usize;
                Ok(RangeResponse {
                    data: object.get(first as usize..end).unwrap_or_default().to_vec(),
                    total: object.len() as u64,
                    etag: etags[index.min(etags.len() - 1)].clone(),
                })
            };
        let viewport = case.get("viewport").filter(|v| !v.is_null());
        let result = prove_with(
            &case["context"],
            viewport,
            case["env"].as_str().unwrap(),
            &mut fetch,
            &mut range,
        );
        let entry = match result {
            Ok(body) => json!({"kind": "ok", "status": 200, "body": body}),
            Err(Fail::Domain(status, body)) => {
                json!({"kind": "error", "status": status.as_u16(), "body": body})
            }
        };
        let mut entry = entry;
        entry["calls"] = Value::Array(calls.into_inner());
        let name = case["name"].as_str().unwrap();
        assert!(
            results.insert(name.to_owned(), entry).is_none(),
            "duplicate E12 replay fixture {name}"
        );
    }
    let native = serde_json::to_string(&results).unwrap();
    if let Some(output) = std::env::var_os("OVG_E12_NATIVE").filter(|path| !path.is_empty()) {
        std::fs::write(output, &native).unwrap();
    }
    super::replay_compare::verify(&native);
}

#[test]
fn hostile_wms_capabilities_stay_linear() {
    // Review regression: one parent with ~240k SRS tokens and ~4,990 child
    // layers, inside the XML size/element limits. Copying the token set per
    // child needed tens of GB; the inherited flag must keep this bounded.
    let tokens = "a ".repeat(230_000);
    let children = "<Layer/>".repeat(4_990);
    let doc = format!(
        "<WMT_MS_Capabilities version=\"1.1.1\"><Capability><Request><GetMap>\
         <Format>image/png</Format></GetMap></Request><Layer><SRS>{tokens}</SRS>\
         {children}</Layer></Capability></WMT_MS_Capabilities>"
    );
    let profile = profile_for(Protocol::Wms, 4326, BBOX);
    let started = std::time::Instant::now();
    let parsed = xml::parse(doc.as_bytes()).expect("within XML limits");
    {
        assert!(
            validate_wms(&parsed, &profile).is_err(),
            "no matching layer"
        );
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    // Inheritance semantics are unchanged: the SRS may come from an ancestor.
    assert!(validate_wms(&xml::parse(WMS_XML.as_bytes()).unwrap(), &profile).is_ok());
}

#[test]
fn json_duplicate_detection_is_linear_and_exact() {
    let many: Vec<String> = (0..60_000).map(|i| format!("\"k{i}\":0")).collect();
    let text = format!("{{{}}}", many.join(","));
    let started = std::time::Instant::now();
    assert!(json::parse(&text).is_some());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    assert!(json::parse(&format!("{{{},\"k7\":1}}", many.join(","))).is_none());
    // A lone surrogate key never equals the valid key that shares its text.
    assert!(json::parse(r#"{"\ud800":1,"a":2}"#).is_some());
}

/// UNVERIFIED (not run). Cases follow CPython 3.13 `ipaddress.IPv6Address`.
#[test]
fn python_ipv6_and_bracketed_authorities() {
    for ok in [
        "::1",
        "::",
        "1::",
        "2001:db8::1",
        "fe80::1%en0",
        "::ffff:1.2.3.4",
        "1:2:3:4:5:6:7:8",
    ] {
        assert!(python_ipv6(ok), "{ok}");
    }
    for bad in [
        "",
        ":",
        "1:2:3",
        "1::2::3",
        "::1%",
        "::1%a%b",
        "1:2:3:4:5:6:7",
        "12345::1",
        "::01.2.3.4",
        "1.2.3.4",
        ":1::",
        "1:::2",
        "::1/64",
        "g::1",
        "1:2:3:4:5:6:7:8:9",
    ] {
        assert!(!python_ipv6(bad), "{bad}");
    }
    for ok in [
        "[::1]",
        "[::1]:443",
        "u@[::1]:443",
        "[v1.x]",
        "[V1.x]",
        "[fe80::1%25en0]",
    ] {
        assert!(bracketed_netloc_valid(ok), "{ok}");
    }
    for bad in [
        "[::1",
        "::1]",
        "x[::1]",
        "[::1]x",
        "[1.2.3.4]",
        "[v1.]",
        "[V1.]",
        "[vz.x]",
        "[]",
    ] {
        assert!(!bracketed_netloc_valid(bad), "{bad}");
    }
    let split = urlsplit("https://u@[2001:DB8::1%en0]:8443/a");
    assert_eq!(split.hostname().as_deref(), Some("2001:db8::1%en0"));
    assert_eq!(split.port(), Ok(Some(8443)));
}
