//! `tile_provider` port: one operator-approved XYZ (TileJSON) or WMTS KVP tile.
use super::json::{parse as parse_json, J};
use super::{
    contains, isclose, j_bbox, near_bbox, png, public_profile, py_float_text, py_int_text,
    py_split, request_url, tile_url, unavailable, urlsplit, xml, Fail, Fetch, Media, Profile,
    TileProfile, GEOJSON_MAX, HALF, MAP_MAX, MAP_SIZE, RADIUS, XML_MAX,
};
use serde_json::{json, Map, Value};

fn geographic_tile_bbox(tile: &TileProfile) -> [f64; 4] {
    let [x0, y0, x1, y1] = tile.bbox();
    let degrees = |v: f64| v * (180.0 / std::f64::consts::PI); // CPython math.degrees
    #[allow(clippy::manual_clamp)] // Python max/min keep a NaN-free result
    let lon = |x: f64| degrees(x / RADIUS).min(180.0).max(-180.0);
    let lat = |y: f64| degrees((y / RADIUS).sinh().atan());
    [lon(x0), lat(y0), lon(x1), lat(y1)]
}

fn xyz(profile: &Profile, tile: &TileProfile, fetch: &mut Fetch) -> Result<Vec<u8>, Fail> {
    let raw = fetch(&profile.endpoint, Media::Json, GEOJSON_MAX)?;
    let url = (|| {
        if raw.len() > GEOJSON_MAX {
            return None;
        }
        let meta = parse_json(std::str::from_utf8(&raw).ok()?)?;
        let int = |k| meta.get(k).and_then(J::int);
        let (min, max) = (int("minzoom")?, int("maxzoom")?);
        let scheme_ok = meta.get("scheme").is_none_or(|s| s.is_str("xyz"));
        let tiles_ok = matches!(meta.get("tiles"), Some(J::Arr(t)) if t.len() == 1 && t[0].is_str(&tile.template));
        let version_ok = ["2.2.0", "3.0.0"].iter().any(|v| meta.get("tilejson").is_some_and(|t| t.is_str(v)));
        let attribution_ok = meta
            .get("attribution")
            .and_then(J::str)
            .is_some_and(|a| *a == profile.attribution);
        if !(matches!(meta, J::Obj(_))
            && version_ok
            && meta.get("name").is_some_and(|n| n.is_str(&profile.layer))
            && scheme_ok
            && attribution_ok
            && tiles_ok
            && 0 <= min
            && min <= i128::from(tile.z)
            && i128::from(tile.z) <= max
            && max <= 30)
        {
            return None;
        }
        let extent = j_bbox(meta.get("bounds"), 4326)?;
        if !contains(&extent, &geographic_tile_bbox(tile)) {
            return None;
        }
        // The advertised URL is never executed; only the approved template.
        let url = tile_url(&tile.template, tile);
        (public_profile(&url) && urlsplit(&url).netloc == urlsplit(&profile.endpoint).netloc)
            .then_some(url)
    })()
    .ok_or_else(unavailable)?;
    fetch(&url, Media::Png, MAP_MAX)
}

fn find_identifier<'a, 'i>(
    parent: xml::El<'a, 'i>,
    kind: &str,
    identifier: &str,
) -> Result<xml::El<'a, 'i>, Fail> {
    let mut found = Vec::new();
    for node in xml::children(parent, kind) {
        if xml::value(node, "Identifier")? == identifier {
            found.push(node);
        }
    }
    match found[..] {
        [one] => Ok(one),
        _ => Err(unavailable()),
    }
}

fn local<'a>(node: xml::El<'a, '_>) -> &'a str {
    xml::tag(node)
}

fn wmts(profile: &Profile, tile: &TileProfile, fetch: &mut Fetch) -> Result<Vec<u8>, Fail> {
    let raw = fetch(
        &request_url(
            profile,
            &[
                ("SERVICE", "WMTS"),
                ("VERSION", "1.0.0"),
                ("REQUEST", "GetCapabilities"),
            ],
        ),
        Media::Xml,
        XML_MAX,
    )?;
    let doc = xml::parse(&raw)?;
    let root = doc.root_element();
    let name = root.tag_name();
    if name.namespace() != Some("http://www.opengis.net/wmts/1.0")
        || name.name() != "Capabilities"
        || xml::attr(root, "version") != Some("1.0.0")
    {
        return Err(unavailable());
    }
    let operations = xml::child(root, "OperationsMetadata")?;
    let get_tile: Vec<_> = xml::children(operations, "Operation")
        .into_iter()
        .filter(|op| xml::attr(*op, "name") == Some("GetTile"))
        .collect();
    let [get_tile] = get_tile[..] else {
        return Err(unavailable());
    };
    // Require advertised KVP support; never follow an advertised OnlineResource.
    let kvp = get_tile
        .descendants()
        .filter(|n| {
            n.is_element()
                && local(*n) == "Constraint"
                && xml::attr(*n, "name") == Some("GetEncoding")
        })
        .flat_map(|c| {
            c.descendants()
                .filter(|n| n.is_element() && local(*n) == "Value")
        })
        .any(|v| xml::text(v).as_deref() == Some("KVP"));
    if !kvp {
        return Err(unavailable());
    }
    let contents = xml::child(root, "Contents")?;
    let layer = find_identifier(contents, "Layer", &profile.layer)?;
    let png = xml::children(layer, "Format")
        .into_iter()
        .any(|f| super::py_strip(&xml::text(f).unwrap_or_default()) == "image/png");
    if !png {
        return Err(unavailable());
    }
    find_identifier(layer, "Style", &tile.style)?;
    let mut links = Vec::new();
    for link in xml::children(layer, "TileMatrixSetLink") {
        if xml::value(link, "TileMatrixSet")? == tile.matrix_set {
            links.push(link);
        }
    }
    let [link] = links[..] else {
        return Err(unavailable());
    };
    let matrix_set = find_identifier(contents, "TileMatrixSet", &tile.matrix_set)?;
    let crs = xml::value(matrix_set, "SupportedCRS")?;
    if ![
        "urn:ogc:def:crs:EPSG::3857",
        "http://www.opengis.net/def/crs/EPSG/0/3857",
        "EPSG:3857",
    ]
    .contains(&crs.as_str())
    {
        return Err(unavailable());
    }
    let matrix = find_identifier(matrix_set, "TileMatrix", &tile.matrix)?;
    let dimension = 1i128 << tile.z;
    let resolution = 2.0 * HALF / (dimension as f64 * f64::from(MAP_SIZE));
    let scale = py_float_text(&xml::value(matrix, "ScaleDenominator")?);
    let corner: Option<Vec<f64>> = py_split(&xml::value(matrix, "TopLeftCorner")?)
        .map(py_float_text)
        .collect();
    let int = |name| -> Result<Option<i128>, Fail> { Ok(py_int_text(&xml::value(matrix, name)?)) };
    let size = Some(i128::from(MAP_SIZE));
    let (Some(scale), Some(corner)) = (scale, corner) else {
        return Err(unavailable());
    };
    if corner.len() != 2
        || !isclose(corner[0], -HALF, 0.0, 1e-5)
        || !isclose(corner[1], HALF, 0.0, 1e-5)
        || !isclose(scale, resolution / 0.00028, 1e-8, 1e-8)
        || int("TileWidth")? != size
        || int("TileHeight")? != size
        || int("MatrixWidth")? != Some(dimension)
        || int("MatrixHeight")? != Some(dimension)
    {
        return Err(unavailable());
    }
    let limits = xml::children(link, "TileMatrixSetLimits");
    if !limits.is_empty() {
        let [limits] = limits[..] else {
            return Err(unavailable());
        };
        let mut chosen = Vec::new();
        for limit in xml::children(limits, "TileMatrixLimits") {
            if xml::value(limit, "TileMatrix")? == tile.matrix {
                chosen.push(limit);
            }
        }
        let [limit] = chosen[..] else {
            return Err(unavailable());
        };
        let mut bounds = [0i128; 4];
        for (b, field) in
            bounds
                .iter_mut()
                .zip(["MinTileRow", "MaxTileRow", "MinTileCol", "MaxTileCol"])
        {
            *b = py_int_text(&xml::value(limit, field)?).ok_or_else(unavailable)?;
        }
        let [minrow, maxrow, mincol, maxcol] = bounds;
        let (x, y) = (i128::from(tile.x), i128::from(tile.y));
        if !(0 <= minrow
            && minrow <= y
            && y <= maxrow
            && maxrow < dimension
            && 0 <= mincol
            && mincol <= x
            && x <= maxcol
            && maxcol < dimension)
        {
            return Err(unavailable());
        }
    }
    let (row, col) = (tile.y.to_string(), tile.x.to_string());
    fetch(
        &request_url(
            profile,
            &[
                ("SERVICE", "WMTS"),
                ("VERSION", "1.0.0"),
                ("REQUEST", "GetTile"),
                ("LAYER", &profile.layer),
                ("STYLE", &tile.style),
                ("FORMAT", "image/png"),
                ("TILEMATRIXSET", &tile.matrix_set),
                ("TILEMATRIX", &tile.matrix),
                ("TILEROW", &row),
                ("TILECOL", &col),
            ],
        ),
        Media::Png,
        MAP_MAX,
    )
}

pub(super) fn tile_preview(
    profile: &Profile,
    fetch: &mut Fetch,
) -> Result<Map<String, Value>, Fail> {
    let Some(tile) = profile
        .tile
        .as_ref()
        .filter(|t| profile.crs == 3857 && near_bbox(&t.bbox(), &profile.bbox))
    else {
        return Err(unavailable());
    };
    let raw = if tile.xyz {
        xyz(profile, tile, fetch)?
    } else {
        wmts(profile, tile, fetch)?
    };
    let mut out = png::verified_png(&raw)?;
    out.insert(
        "sample".into(),
        json!({"kind": if tile.xyz { "xyz" } else { "wmts" }, "z": tile.z, "x": tile.x, "y": tile.y}),
    );
    Ok(out)
}
