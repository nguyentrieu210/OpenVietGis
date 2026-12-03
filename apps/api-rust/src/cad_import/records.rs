//! Read R2010+ text DXF group pairs the way ezdxf 1.4.5 loads them (tagger,
//! `load_dxf_structure`, `DXFNamespace` handle/owner loop, entity database,
//! `EntitySection` layout routing, `entity_linker`). UNVERIFIED in Rust: every
//! rule below was derived from the ezdxf source and Python probes. What this
//! port cannot reproduce (kinds with bespoke loaders, geometry beyond the five
//! mapped kinds, `doc.write` serialisation) is unsupported; see the
//! `Compatibility` sites.
use super::{CadError, Result};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// The reference refuses uploads above this size (also enforced by the callers).
pub(super) const MAX_BYTES: usize = 25 * 1024 * 1024;
/// The reference raises CAD_ENTITY_LIMIT at the 10 001st model-space entity;
/// `read` keeps one more so the caller can raise it at the same position.
pub(super) const MAX_ENTITIES: usize = 10_000;

/// Resource caps for hostile input; every breach is a stable 422 code.
pub(super) struct Limits {
    pub deadline: Instant,
    /// Group pairs kept by `pairs`.
    pub tags: usize,
    /// Pairs of a single record.
    pub entity_tags: usize,
    /// VERTEX/ATTRIB records of one compound entity.
    pub children: usize,
    /// Bytes retained for handles (our copy, the database key, hash overhead).
    pub retained: usize,
}
impl Limits {
    pub(super) fn standard() -> Self {
        Self {
            deadline: Instant::now() + Duration::from_secs(10),
            tags: 3_000_000,
            entity_tags: 500_000,
            children: 200_000,
            retained: 48 * 1024 * 1024,
        }
    }
    fn within(&self) -> Result<()> {
        if Instant::now() >= self.deadline {
            return Err(CadError::coded(
                "CAD_PARSE_DEADLINE",
                "DXF parse deadline exceeded",
            ));
        }
        Ok(())
    }
    /// Checks the deadline on the first call and then every 1024th.
    fn tick(&self, n: &mut usize) -> Result<()> {
        let due = *n & 0x3FF == 0;
        *n += 1;
        if due {
            self.within()?;
        }
        Ok(())
    }
    fn guard(&self, record: &Tags<'_>) -> Result<()> {
        if record.len() > self.entity_tags {
            return Err(CadError::coded(
                "CAD_ENTITY_TAG_LIMIT",
                "DXF entity tag limit exceeded",
            ));
        }
        Ok(())
    }
}

pub(super) type Tags<'a> = [(u16, &'a str)];
pub(super) struct Entity<'a> {
    pub kind: &'a str,
    pub handle: String,
    pub layer: &'a str,
    pub tags: &'a Tags<'a>,
    /// Reference mapping cannot read a layer for this record.
    pub missing_layer: bool,
    /// Stored in the `*Model_Space` BLOCK definition instead of ENTITIES.
    pub model_block: bool,
}
/// ezdxf stores one value per group code; the last occurrence wins.
pub(super) fn attr<'a>(tags: &'a Tags<'a>, code: u16) -> Option<&'a str> {
    tags.iter().rev().find(|p| p.0 == code).map(|p| p.1)
}
pub(super) fn num(tags: &Tags<'_>, code: u16, default: f64) -> Result<f64> {
    attr(tags, code).map_or(Ok(default), |v| {
        v.trim().parse().map_err(|_| CadError::Compatibility)
    })
}
pub(super) fn integer(tags: &Tags<'_>, code: u16, default: i32) -> Result<i32> {
    attr(tags, code).map_or(Ok(default), integer_tag)
}
pub(super) struct Drawing<'a> {
    pub version: &'a str,
    pub units: i32,
    pub entities: Vec<Entity<'a>>,
}

fn invalid_dxf(message: &str) -> CadError {
    CadError::Validation("INVALID_DXF", format!("invalid DXF document: {message}"))
}

/// Python `int(text, radix)`: ASCII whitespace stripped, optional sign, a
/// `0x` prefix for radix 16, single underscores between digits. `Ok(None)` is
/// the ValueError case; non-ASCII text (Unicode digits and spaces) defers.
fn py_int(text: &str, radix: u32) -> Result<Option<i128>> {
    if !text.is_ascii() {
        return Err(CadError::Compatibility);
    }
    let space = |c: char| c.is_ascii_whitespace() || matches!(c, '\x0b' | '\x1c'..='\x1f');
    let mut body = text.trim_matches(space);
    let negative = body.starts_with('-');
    if negative || body.starts_with('+') {
        body = &body[1..];
    }
    let mut prefixed = false;
    if radix == 16 {
        if let Some(rest) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            body = rest;
            prefixed = true;
        }
    }
    if prefixed && body.starts_with('_') {
        body = &body[1..];
    }
    let mut value: i128 = 0;
    let mut after_digit = false;
    for c in body.chars() {
        if c == '_' {
            if !after_digit {
                return Ok(None);
            }
            after_digit = false;
            continue;
        }
        let Some(digit) = c.to_digit(radix) else {
            return Ok(None);
        };
        value = value
            .checked_mul(i128::from(radix))
            .and_then(|v| v.checked_add(i128::from(digit)))
            .ok_or(CadError::Compatibility)?;
        after_digit = true;
    }
    if !after_digit {
        return Ok(None);
    }
    Ok(Some(if negative { -value } else { value }))
}

/// ezdxf `ascii_tags_loader` + the code-0 strip of `tag_compiler`: lines end
/// at `\n` only (a `\r` stays in the value), comments (code 999) are dropped, and
/// reading stops after the first pair whose raw value is exactly `EOF` under code
/// 0 (probed with ezdxf 1.4.5: "EOF\r" does not stop it, later tags are read) or
/// silently at a trailing code line without a value.
pub(super) fn pairs<'a>(text: &'a str, limits: &Limits) -> Result<Vec<(u16, &'a str)>> {
    let mut lines = text.split_inclusive('\n');
    let mut pairs = Vec::new();
    let mut seen = 0usize;
    while let Some(code_line) = lines.next() {
        let Some(value_line) = lines.next() else {
            break;
        };
        limits.tick(&mut seen)?;
        let code = py_int(code_line, 10)?
            .and_then(|c| u16::try_from(c).ok())
            .ok_or(CadError::Compatibility)?;
        let value = value_line.strip_suffix('\n').unwrap_or(value_line);
        if code != 999 {
            if pairs.len() >= limits.tags {
                return Err(CadError::coded("CAD_TAG_LIMIT", "DXF tag limit exceeded"));
            }
            pairs.push((code, if code == 0 { value.trim() } else { value }));
        }
        if code == 0 && value == "EOF" {
            break;
        }
    }
    Ok(pairs)
}

/// ezdxf `load_dxf_structure`: tags outside sections are ignored, a repeated
/// section name replaces the earlier one, and the same structure errors.
fn sections<'a>(tags: &'a Tags<'a>) -> Result<Vec<(&'a str, &'a Tags<'a>)>> {
    let mut out: Vec<(&str, &Tags)> = Vec::new();
    let (mut open, mut eof) = (None, false);
    for (i, &(code, value)) in tags.iter().enumerate() {
        if code != 0 {
            continue;
        }
        match value {
            "SECTION" => {
                if open.is_some() {
                    return Err(invalid_dxf("DXFStructureError: missing ENDSEC tag."));
                }
                open = Some(i);
            }
            "ENDSEC" => {
                let Some(start) = open.take() else {
                    return Err(invalid_dxf(
                        "DXFStructureError: found ENDSEC tag without previous SECTION tag.",
                    ));
                };
                if tags.get(start + 1).map(|p| p.0) != Some(2) {
                    return Err(invalid_dxf(
                        "DXFStructureError: missing required section NAME tag (2, name) at start of section.",
                    ));
                }
                let name = tags[start + 1].1;
                out.retain(|s| s.0 != name);
                out.push((name, &tags[start + 2..i]));
            }
            "EOF" => eof = true,
            _ => {}
        }
    }
    if open.is_some() {
        return Err(invalid_dxf("DXFStructureError: missing ENDSEC tag."));
    }
    if !eof {
        return Err(invalid_dxf("DXFStructureError: missing EOF tag."));
    }
    Ok(out)
}

/// The records of a section; tags after the name tag belong to the header.
fn records<'a>(content: &'a Tags<'a>) -> Vec<&'a Tags<'a>> {
    let start = content
        .iter()
        .position(|p| p.0 == 0)
        .unwrap_or(content.len());
    content[start..].chunk_by(|_, next| next.0 != 0).collect()
}

/// `DXFNamespace.__init__`: scan the base class (tags before the first `100`)
/// for the handle and owner; the scan stops once both are non-empty.
fn base_identity<'a>(
    plain: &[(u16, &'a str)],
    handle_code: u16,
) -> (Option<&'a str>, Option<&'a str>) {
    let (mut handle, mut owner): (Option<&str>, Option<&str>) = (None, None);
    for &(code, value) in plain.iter().take_while(|p| p.0 != 100) {
        if code == handle_code {
            handle = Some(value);
            if owner.is_some_and(|o| !o.is_empty()) {
                break;
            }
        } else if code == 330 {
            owner = Some(value);
            if handle.is_some_and(|h| !h.is_empty()) {
                break;
            }
        }
    }
    (handle, owner)
}

/// The entity database as it is when ENTITIES is bound: every TABLES handle is
/// taken, a missing handle is generated from `$HANDSEED` like `EntityDB.add`.
/// BLOCKS and OBJECTS are bound after ENTITIES in ezdxf and are not in it
/// (probed with ezdxf 1.4.5: generated handles may collide with BLOCKS handles).
struct Db {
    used: HashSet<String>,
    next: i128,
    /// A TABLES record without handle consumed generated handles we cannot
    /// reproduce without loading the table entry.
    unreproducible: bool,
    retained: usize,
    cap: usize,
}
fn check_handle(handle: &str) -> Result<()> {
    if handle == "0" || py_int(handle, 16)?.is_none() {
        return Err(invalid_dxf(&format!("Invalid handle {handle}.")));
    }
    Ok(())
}
impl Db {
    fn keep(&mut self, handle: &str) -> Result<()> {
        self.retained += handle.len() * 2 + 64;
        if self.retained > self.cap {
            return Err(CadError::coded(
                "CAD_RETAINED_LIMIT",
                "DXF retained data limit exceeded",
            ));
        }
        Ok(())
    }
    fn bind(&mut self, handle: Option<&str>) -> Result<String> {
        if let Some(handle) = handle {
            check_handle(handle)?;
            self.keep(handle)?;
            self.used.insert(handle.to_owned());
            return Ok(handle.to_owned());
        }
        if self.unreproducible {
            return Err(CadError::Compatibility);
        }
        loop {
            let candidate = format!("{:X}", self.next);
            self.next = self.next.checked_add(1).ok_or(CadError::Compatibility)?;
            if self.used.insert(candidate.clone()) {
                self.keep(&candidate)?;
                return Ok(candidate);
            }
        }
    }
}

/// Group-stripped, extended-data-free view of a record (see `entity_end`).
fn bind_record(db: &mut Db, full: &Tags<'_>) -> Result<String> {
    let rec = &full[..entity_end(full)];
    let plain = without_annotations(rec)?;
    db.bind(base_identity(&plain, 5).0)
}

/// ezdxf `entity_linker`: the first record that is neither the expected child
/// nor SEQEND inside a POLYLINE or INSERT-with-attributes compound. The message
/// names the offending record type (ezdxf/entities/subentity.py), not the
/// expected one.
fn link_error(recs: &[&Tags<'_>]) -> Result<Option<String>> {
    let mut expected: Option<&str> = None;
    for rec in recs {
        let kind = rec[0].1;
        match expected {
            Some(_) if kind == "SEQEND" => expected = None,
            Some(child) if kind == child => {}
            Some(_) => {
                return Ok(Some(format!(
                    "invalid DXF document: Expected DXF entity {kind} or SEQEND"
                )))
            }
            None => match kind {
                "POLYLINE" => expected = Some("VERTEX"),
                "INSERT" if integer(&rec[..entity_end(rec)], 66, 0)? != 0 => {
                    expected = Some("ATTRIB")
                }
                _ => {}
            },
        }
    }
    Ok(None)
}

/// ASCII text of a numeric tag: whitespace (Python's strip set) around an
/// optionally signed decimal integer, or float without exponent/inf/nan tricks.
fn strict_number(value: &str, float: bool) -> bool {
    let space = |c: char| c.is_ascii_whitespace() || matches!(c, '\x0b' | '\x1c'..='\x1f');
    let text = value.trim_matches(space);
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !float {
        return digits(text);
    }
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e.strip_prefix(['+', '-']).unwrap_or(e))),
        None => (text, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) || (whole.is_empty() && digits(fraction)))
        && plain(whole)
        && plain(fraction)
        && exponent.is_none_or(digits)
}

/// ezdxf `tag_compiler` raises DXFStructureError for a value it cannot convert
/// to the type of its group code, for a point without its y coordinate and for
/// odd binary data. Its diagnostic line number counts non-comment tags.
fn compile_check(tags: &Tags<'_>) -> Result<()> {
    let mut i = 0;
    while i < tags.len() {
        let (code, value) = tags[i];
        i += 1;
        let ok = match code {
            10..=18 | 110..=112 | 210..=213 | 1010..=1013 => {
                let Some(&(y_code, y)) = tags.get(i) else {
                    return Err(CadError::Compatibility);
                };
                i += 1;
                if y_code != code + 10 {
                    return Err(invalid_dxf(&format!(
                        "Missing required y coordinate near line: {}.",
                        i * 2
                    )));
                }
                let mut ok = strict_number(y, true);
                if let Some(&(z_code, z)) = tags.get(i) {
                    if z_code == code + 20 {
                        ok &= strict_number(z, true);
                        i += 1;
                    }
                }
                ok && strict_number(value, true)
            }
            310..=319 | 1004 => {
                value.len() % 2 == 0 && value.bytes().all(|b| b.is_ascii_hexdigit())
            }
            60..=79
            | 90..=99
            | 160..=179
            | 270..=299
            | 370..=389
            | 400..=409
            | 420..=429
            | 440..=459
            | 1060..=1071 => strict_number(value, false) || integer_tag(value).is_ok(),
            19..=59 | 113..=149 | 214..=239 | 460..=469 | 1014..=1059 => {
                let valid = strict_number(value, true);
                // Keep the verbatim value in short diagnostics without
                // copying an upload-sized tag into the native response.
                if !valid && value.len() <= 128 && clearly_invalid_float(value) {
                    return Err(invalid_dxf(&format!(
                        "Invalid tag (code={code}, value=\"{value}\") near line: {}.",
                        i * 2
                    )));
                }
                valid
            }
            _ => true,
        };
        if !ok {
            return Err(CadError::Compatibility);
        }
    }
    Ok(())
}

/// ezdxf converts decimal spellings of integer tags through float and
/// truncates toward zero. Out-of-range values still require the adapter.
fn integer_tag(value: &str) -> Result<i32> {
    let value = value.trim();
    if let Ok(integer) = value.parse() {
        return Ok(integer);
    }
    if !strict_number(value, true) {
        return Err(CadError::Compatibility);
    }
    let number = value
        .parse::<f64>()
        .map_err(|_| CadError::Compatibility)?
        .trunc();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&number) {
        return Err(CadError::Compatibility);
    }
    Ok(number as i32)
}

/// Python also accepts Unicode digits, separators and special float values.
/// This checks a spelling that already failed the native decimal grammar.
fn clearly_invalid_float(value: &str) -> bool {
    let body = value.trim();
    let body = body.strip_prefix(['+', '-']).unwrap_or(body);
    value.is_ascii()
        && !body.contains('_')
        && !["nan", "inf", "infinity"]
            .iter()
            .any(|special| body.eq_ignore_ascii_case(special))
}

fn is_underlay(kind: &str) -> bool {
    matches!(kind, "PDFUNDERLAY" | "DWFUNDERLAY" | "DGNUNDERLAY")
}

fn table_has_name(plain: &[(u16, &str)]) -> bool {
    plain
        .iter()
        .take_while(|&&(code, _)| code != 100)
        .any(|&(code, _)| code == 2)
}

/// The VIEWPORT shape whose ezdxf load cannot fail: the reference resolves
/// frozen layer handles (`331`) after loading and can raise on a non-layer.
fn standard_viewport(version: &str, plain: &[(u16, &str)]) -> bool {
    matches!(version, "AC1024" | "AC1027" | "AC1032")
        && plain
            .iter()
            .filter_map(|&(code, value)| (code == 100).then_some(value))
            .eq(["AcDbEntity", "AcDbViewport"])
        && !plain.iter().any(|&(code, _)| code == 331)
}

/// MULTILEADER context data that `MLeaderContext.load` (ezdxf 1.4.5) cannot
/// fail on: one `300 CONTEXT_DATA{ ... 301 }` block (or none), with LEADER
/// (`302`/`303`) only at its top level and LEADER_LINE (`304`/`305`) only
/// inside a LEADER. Any other nesting trips an assertion or unpack there.
fn qualified_mleader(plain: &[(u16, &str)]) -> bool {
    let (mut opened, mut closed, mut depth) = (false, false, 0u8);
    for &(code, value) in plain.iter().skip_while(|&&p| p != (100, "AcDbMLeader")) {
        let inside = opened && !closed;
        match code {
            300 if !opened && value == "CONTEXT_DATA{" => opened = true,
            301 if inside && depth == 0 && value == "}" => closed = true,
            300 | 301 => return false,
            302 if inside && depth == 0 && value == "LEADER{" => depth = 1,
            302 if inside => return false,
            303 if inside && depth == 1 => depth = 0,
            304 if inside && value == "LEADER_LINE{" => {
                if depth != 1 {
                    return false;
                }
                depth = 2;
            }
            305 if inside && depth == 2 => depth = 1,
            _ => {}
        }
    }
    opened == closed
}

pub(super) fn read<'a>(tags: &'a Tags<'a>, limits: &Limits) -> Result<Drawing<'a>> {
    if let Err(error) = compile_check(tags) {
        // An earlier structure error can take precedence over the bad tag.
        // Use the reference adapter when these stages both see a fault.
        if matches!(error, CadError::Validation(_, _)) && sections(tags).is_err() {
            return Err(CadError::Compatibility);
        }
        return Err(error);
    }
    let sections = sections(tags)?;
    // A CRLF file (what AutoCAD writes) keeps the CR in every value, so no
    // section name matches and ezdxf loads an empty R12 document; the caller
    // then reports the version as unsupported (336 of 336 CRLF variants of the
    // oracle drawings and a bad-handle and a broken-compound variant, probed).
    // Anything else without a readable $ACADVER still defers.
    if !sections.is_empty() && sections.iter().all(|s| s.0.ends_with('\r')) {
        return Ok(Drawing {
            version: "AC1009",
            units: 0,
            entities: Vec::new(),
        });
    }
    let section = |name: &str| sections.iter().find(|s| s.0 == name).map(|s| s.1);
    let (mut version, mut units, mut seed) = (None, 0, None);
    for pair in section("HEADER").unwrap_or_default().windows(2) {
        match (pair[0], pair[1]) {
            ((9, "$ACADVER"), (1, v)) => version = Some(v),
            ((9, "$INSUNITS"), (70, u)) => {
                units = integer_tag(u)?;
            }
            ((9, "$HANDSEED"), (5, v)) => seed = Some(v),
            _ => {}
        }
    }
    // CLASSES records normally carry no handles. Leave noncanonical
    // records with raw group 5 here to the compatibility adapter.
    if section("CLASSES").is_some_and(|s| s.iter().any(|p| p.0 == 5)) {
        return Err(CadError::Compatibility);
    }
    // Drawing._validate_handle_seed + HandleGenerator: invalid or < 1 means 1.
    let next = match seed {
        Some(seed) => py_int(seed, 16)?.filter(|&v| v >= 1).unwrap_or(1),
        None => 1,
    };
    let mut db = Db {
        used: HashSet::new(),
        next,
        unreproducible: false,
        retained: 0,
        cap: limits.retained,
    };
    let (mut model_owner, mut paper_owner) = (None, None);
    let mut ticks = 0usize;
    for rec in records(section("TABLES").unwrap_or_default()) {
        limits.tick(&mut ticks)?;
        limits.guard(rec)?;
        let kind = rec[0].1;
        if matches!(kind, "CLASS" | "VIEWPORT") || is_underlay(kind) {
            return Err(CadError::Compatibility);
        }
        let rec = &rec[..entity_end(rec)];
        let plain = strip_groups(rec)?;
        if kind == "TABLE" && !table_has_name(&plain) {
            return Err(CadError::Compatibility);
        }
        let (handle, _) = base_identity(&plain, if kind == "DIMSTYLE" { 105 } else { 5 });
        match handle {
            Some(h) => {
                db.bind(Some(h))?;
            }
            None if matches!(kind, "TABLE" | "ENDTAB") => {}
            None => db.unreproducible = true,
        }
        if kind != "BLOCK_RECORD" {
            continue;
        }
        let owner = match attr(rec, 2) {
            Some(n) if n.eq_ignore_ascii_case("*Model_Space") => &mut model_owner,
            Some(n) if n.eq_ignore_ascii_case("*Paper_Space") => &mut paper_owner,
            _ => continue,
        };
        if owner.is_some() {
            return Err(CadError::Compatibility);
        }
        *owner = handle;
    }
    let version = version.ok_or(CadError::Compatibility)?;
    let recs = records(section("ENTITIES").ok_or(CadError::Compatibility)?);
    let mut structure_error: Option<String> = None;
    let mut needs_standard_layout = false;
    let mut out = Vec::new();
    let mut k = 0;
    while k < recs.len() {
        limits.tick(&mut ticks)?;
        let full = recs[k];
        limits.guard(full)?;
        k += 1;
        let rec = &full[..entity_end(full)];
        let kind = rec[0].1;
        let plain = without_annotations(rec)?;
        if kind == "TABLE" {
            // TableHead reads the name from its base class before binding
            // the handle or checking layout membership.
            if matches!(version, "AC1024" | "AC1027" | "AC1032") && !table_has_name(&plain) {
                return Err(invalid_dxf("2"));
            }
            return Err(CadError::Compatibility);
        }
        if kind == "CLASS" {
            // DXFClass skips base attributes, so raw handles and paper flags
            // have no effect. Keep the model-space row in order: the missing
            // layer is seen during mapping, after binding and link checks.
            needs_standard_layout = true;
            if out.len() <= MAX_ENTITIES {
                out.push(Entity {
                    kind,
                    handle: String::new(),
                    layer: "0",
                    tags: rec,
                    missing_layer: true,
                    model_block: false,
                });
            }
            continue;
        }
        let (handle, owner) = base_identity(&plain, 5);
        let viewport = kind == "VIEWPORT";
        if viewport {
            // The reference resolves frozen layer handles for both model and
            // paper space before the latter is excluded from mapping.
            if !standard_viewport(version, &plain) {
                return Err(CadError::Compatibility);
            }
            needs_standard_layout = true;
        }
        let underlay = is_underlay(kind);
        if underlay {
            // The reference loader reads subclass 2 by position and reports a
            // missing one before binding this record or excluding paper space.
            let mut classes = plain
                .iter()
                .filter_map(|&(code, value)| (code == 100).then_some(value));
            let entity_class = classes.next();
            let reference_class = classes.next();
            if entity_class != Some("AcDbEntity") || classes.next().is_some() {
                return Err(CadError::Compatibility);
            }
            if reference_class != Some("AcDbUnderlayReference") {
                if !matches!(version, "AC1024" | "AC1027" | "AC1032") {
                    return Err(CadError::Compatibility);
                }
                if reference_class.is_none() {
                    let handle = handle.unwrap_or("None");
                    if handle.len() > 128 {
                        return Err(CadError::Compatibility);
                    }
                    return Err(invalid_dxf(&format!(
                        "missing 'AcDbUnderlayReference' subclass in {kind}(#{handle})"
                    )));
                }
            }
            needs_standard_layout = true;
        }
        let handle = db.bind(handle)?;
        // ezdxf's model space yields a compound owner once; its VERTEX/ATTRIB
        // records and the closing SEQEND are not separate entities (entity_linker
        // in ezdxf/entities/subentity.py). A VERTEX, ATTRIB or SEQEND outside a
        // compound is an ordinary identity-only row.
        let child = match kind {
            "POLYLINE" => Some("VERTEX"),
            "INSERT" if integer(rec, 66, 0)? != 0 => Some("ATTRIB"),
            _ => None,
        };
        if let Some(child) = child {
            let mut children = 0usize;
            while recs.get(k).is_some_and(|r| r[0] == (0, child)) {
                limits.tick(&mut ticks)?;
                children += 1;
                if children > limits.children {
                    return Err(CadError::coded(
                        "CAD_VERTEX_LIMIT",
                        "DXF compound entity child limit exceeded",
                    ));
                }
                limits.guard(recs[k])?;
                bind_record(&mut db, recs[k])?;
                k += 1;
            }
            match recs.get(k) {
                Some(r) if r[0] == (0, "SEQEND") => {
                    bind_record(&mut db, r)?;
                    k += 1;
                }
                // A compound still open at ENDSEC is accepted without SEQEND.
                None => {}
                // Any other record makes the linker raise DXFStructureError; the
                // first one wins, and it is reported only if nothing else defers.
                Some(r) => {
                    structure_error.get_or_insert_with(|| {
                        format!(
                            "invalid DXF document: Expected DXF entity {} or SEQEND",
                            r[0].1
                        )
                    });
                }
            }
        }
        // The reference stops at the 10 001st model-space entity; later records
        // only matter for the binding errors above.
        if out.len() > MAX_ENTITIES {
            continue;
        }
        let cut = rec.len() < full.len();
        out.extend(graphic(
            rec,
            cut,
            &plain,
            handle,
            owner,
            (model_owner, paper_owner),
        )?);
    }
    // ezdxf binds BLOCKS and OBJECTS after ENTITIES; only their handles can fail
    // there (they are not part of the database consulted above).
    let blocks = records(section("BLOCKS").unwrap_or_default());
    let objects = records(section("OBJECTS").unwrap_or_default());
    for (in_blocks, rec) in blocks
        .iter()
        .map(|r| (true, r))
        .chain(objects.iter().map(|r| (false, r)))
    {
        limits.tick(&mut ticks)?;
        limits.guard(rec)?;
        let kind = rec[0].1;
        // These records can affect document setup and layout membership
        // in BLOCKS or OBJECTS; keep that interpretation with the adapter.
        if matches!(kind, "CLASS" | "TABLE") || is_underlay(kind) {
            return Err(CadError::Compatibility);
        }
        let rec = &rec[..entity_end(rec)];
        // Inactive paper layouts keep their viewports in BLOCKS; they never
        // reach model space, so only their load has to succeed.
        if kind == "VIEWPORT" {
            if !in_blocks || !standard_viewport(version, &without_annotations(rec)?) {
                return Err(CadError::Compatibility);
            }
            needs_standard_layout = true;
        }
        if let (Some(handle), _) = base_identity(&strip_groups(rec)?, 5) {
            check_handle(handle)?;
        }
    }
    // BlocksSection is built (and linked) before EntitySection.
    if let Some(message) = link_error(&blocks)? {
        return Err(CadError::Validation("INVALID_DXF", message));
    }
    if let Some(message) = structure_error {
        return Err(CadError::Validation("INVALID_DXF", message));
    }
    // BlocksSection links the `*Model_Space` definition into model space before
    // EntitySection appends ENTITIES, so its rows come first and number the
    // `dxf_N` Feature IDs of everything after them.
    let defined = model_block_records(&blocks)?;
    if !defined.is_empty() {
        if !matches!(version, "AC1024" | "AC1027" | "AC1032") {
            return Err(CadError::Compatibility);
        }
        needs_standard_layout = true;
        let mut rows = model_block_entities(
            defined,
            (model_owner, paper_owner),
            &db,
            (&blocks[..], &objects[..]),
            limits,
        )?;
        rows.append(&mut out);
        rows.truncate(MAX_ENTITIES + 1);
        out = rows;
    }
    // The qualified entity loaders require a standard document layout.
    if needs_standard_layout
        && objects
            .first()
            .is_some_and(|rec| rec[0] != (0, "DICTIONARY"))
    {
        return Err(CadError::Compatibility);
    }
    Ok(Drawing {
        version,
        units,
        entities: out,
    })
}

/// Load one bound graphic record the way its ezdxf loader feeds the reference
/// mapping, shared by ENTITIES and the model-space BLOCK definition. `None` is
/// a paper-space record. `cut` means XDATA or an embedded object ended `rec`.
fn graphic<'a>(
    rec: &'a Tags<'a>,
    cut: bool,
    plain: &[(u16, &'a str)],
    handle: String,
    owner: Option<&str>,
    (model_owner, paper_owner): (Option<&str>, Option<&str>),
) -> Result<Option<Entity<'a>>> {
    let kind = rec[0].1;
    let underlay = is_underlay(kind);
    let viewport = kind == "VIEWPORT";
    let unknown = !REGISTERED.contains(&kind);
    // Loaders that read every subclass (`simple_dxfattribs_loader`) keep the
    // last value of each group code across all subclasses, the base class
    // included (probed for every SIMPLE kind); the others read AcDbEntity only.
    let simple = SIMPLE.contains(&kind);
    let paper = match owner {
        Some(o) if Some(o) == model_owner => false,
        Some(o) if Some(o) == paper_owner => true,
        _ => paper_flag(plain, simple, unknown)?,
    };
    if paper {
        if plain.iter().find(|p| p.0 == 100).map(|p| p.1) != Some("AcDbEntity") {
            return Err(CadError::Compatibility);
        }
        return Ok(None);
    }
    if attr(plain, 410).is_some_and(|v| !v.eq_ignore_ascii_case("Model")) {
        return Err(CadError::Compatibility);
    }
    let classes: Vec<_> = plain.iter().filter(|p| p.0 == 100).map(|p| p.1).collect();
    let expected: &[&str] = match kind {
        "POINT" => &["AcDbEntity", "AcDbPoint"],
        "LINE" => &["AcDbEntity", "AcDbLine"],
        "ARC" => &["AcDbEntity", "AcDbCircle", "AcDbArc"],
        "CIRCLE" => &["AcDbEntity", "AcDbCircle"],
        "LWPOLYLINE" => &["AcDbEntity", "AcDbPolyline"],
        // Reported by the reference as unsupported rows, never as geometry
        // (each verified by tests/rust-parity/e10_dxf_compat_oracle.py).
        "TEXT" | "MTEXT" | "HATCH" | "SPLINE" | "ELLIPSE" | "3DFACE" | "SOLID" | "DIMENSION"
        | "POLYLINE" | "INSERT" | "XLINE" | "RAY" | "TRACE" | "MESH" | "ATTDEF" | "ATTRIB"
        | "VERTEX" | "SEQEND" => &[],
        // UNVERIFIED (not run): model, annotation and tolerance records with the
        // class chains ezdxf 1.4.5 writes (R2010/R2013/R2018 probes); the
        // reference lists them as unsupported rows. Any other chain defers
        // (a missing subclass makes some loaders raise). LOFTEDSURFACE,
        // REVOLVEDSURFACE and SWEPTSURFACE use the DXF reference's chains (no
        // ezdxf probe): they are reported as loss, never turned into geometry.
        "MULTILEADER" | "MLEADER" => &["AcDbEntity", "AcDbMLeader"],
        "ACAD_TABLE" => &["AcDbEntity", "AcDbBlockReference", "AcDbTable"],
        "3DSOLID" => &["AcDbEntity", "AcDbModelerGeometry", "AcDb3dSolid"],
        "REGION" | "BODY" => &["AcDbEntity", "AcDbModelerGeometry"],
        "SURFACE" | "PLANESURFACE" => &["AcDbEntity", "AcDbModelerGeometry", "AcDbSurface"],
        "EXTRUDEDSURFACE" => &[
            "AcDbEntity",
            "AcDbModelerGeometry",
            "AcDbSurface",
            "AcDbExtrudedSurface",
        ],
        "LOFTEDSURFACE" => &[
            "AcDbEntity",
            "AcDbModelerGeometry",
            "AcDbSurface",
            "AcDbLoftedSurface",
        ],
        "REVOLVEDSURFACE" => &[
            "AcDbEntity",
            "AcDbModelerGeometry",
            "AcDbSurface",
            "AcDbRevolvedSurface",
        ],
        "SWEPTSURFACE" => &[
            "AcDbEntity",
            "AcDbModelerGeometry",
            "AcDbSurface",
            "AcDbSweptSurface",
        ],
        "TOLERANCE" => &["AcDbEntity", "AcDbFcf"],
        "LIGHT" => &["AcDbEntity", "AcDbLight"],
        "SHAPE" => &["AcDbEntity", "AcDbShape"],
        "OLE2FRAME" | "ACAD_PROXY_ENTITY" => &["AcDbEntity"],
        "ARC_DIMENSION" => &["AcDbEntity", "AcDbDimension", "AcDbArcDimension"],
        "LARGE_RADIAL_DIMENSION" => &["AcDbEntity", "AcDbDimension", "AcDbRadialDimensionLarge"],
        "MPOLYGON" => &["AcDbEntity", "AcDbMPolygon"],
        // ezdxf 1.4.5 reports HELIX as unsupported in R2010, R2013 and R2018.
        "HELIX" => &["AcDbEntity", "AcDbSpline", "AcDbHelix"],
        // UNVERIFIED (not run): class chains as written by ezdxf 1.4.5; the
        // reference lists them as unsupported rows. Any other chain defers.
        "IMAGE" => &["AcDbEntity", "AcDbRasterImage"],
        "WIPEOUT" => &["AcDbEntity", "AcDbWipeout"],
        "LEADER" => &["AcDbEntity", "AcDbLeader"],
        "MLINE" => &["AcDbEntity", "AcDbMline"],
        // The indexed loader is checked before paper-space exclusion.
        // Reference and geometry tags stay opaque to mapping.
        _ if underlay || viewport => &[],
        // DXFTagStorage: any chain; the reference fails on `dxf.layer`.
        _ if unknown => &[],
        // Registered classes without a verified loader still defer.
        _ => return Err(CadError::Compatibility),
    };
    // The LINE loader reads visible attributes across subclasses. If
    // extended data cuts off its subclass, missing endpoints default to
    // the origin and the hidden tags must stay out of the geometry.
    let line_before_extended_data = kind == "LINE" && classes == ["AcDbEntity"] && cut;
    if classes.first() != Some(&"AcDbEntity")
        || (!expected.is_empty() && classes != expected && !line_before_extended_data)
        || (matches!(kind, "MULTILEADER" | "MLEADER") && !qualified_mleader(plain))
    {
        return Err(CadError::Compatibility);
    }
    // Simple loaders keep the last value of every code. The other loaders
    // recover misplaced graphic attributes in kind-specific ways, so a
    // repeated identity or mapped field defers (vertex fields may repeat
    // only for LWPOLYLINE).
    let layer = if kind == "ACAD_TABLE" {
        // Tag storage in ezdxf: AcDbEntity attributes are never loaded, so the
        // reference reports the default layer whatever the record says.
        None
    } else if simple || unknown {
        plain.iter().rev().find(|p| p.0 == 8).map(|p| p.1)
    } else {
        // These loaders recover the first layer tag from their own
        // subclasses only when AcDbEntity did not supply one.
        let recover_until = match kind {
            "LWPOLYLINE" | "TOLERANCE" => 2,
            "ATTRIB" | "ATTDEF" => 3,
            _ => 1,
        };
        let mut subclass = 0;
        let mut entity_layer = None;
        let mut recovered_layer = None;
        let identity_only = !matches!(kind, "POINT" | "LINE" | "ARC" | "CIRCLE" | "LWPOLYLINE");
        let mut seen = [false; 391];
        for &(code, value) in plain {
            if code == 100 {
                subclass += 1;
            }
            if code == 8 {
                if subclass == 1 {
                    entity_layer = Some(value);
                } else if (2..=recover_until).contains(&subclass) {
                    recovered_layer.get_or_insert(value);
                    continue;
                } else {
                    return Err(CadError::Compatibility);
                }
            }
            let checked = if identity_only {
                matches!(code, 8 | 67 | 410)
            } else {
                !(matches!(code, 5 | 100 | 330)
                    || (kind == "LWPOLYLINE" && matches!(code, 10 | 20 | 40 | 41 | 42 | 91)))
            };
            if !checked {
                continue;
            }
            if let Some(flag) = seen.get_mut(usize::from(code)) {
                if *flag {
                    return Err(CadError::Compatibility);
                }
                *flag = true;
            }
        }
        entity_layer.or(recovered_layer)
    };
    Ok(Some(Entity {
        kind,
        handle,
        layer: layer.unwrap_or("0"),
        tags: rec,
        missing_layer: unknown,
        model_block: false,
    }))
}

/// The records of the populated `*Model_Space` definition, empty when there is
/// none. Only one definition closed by its own ENDBLK is qualified; unnamed,
/// legacy-named, repeated or unterminated model blocks stay with the adapter.
fn model_block_records<'r, 'a>(blocks: &'r [&'a Tags<'a>]) -> Result<&'r [&'a Tags<'a>]> {
    let mut found: &[&Tags] = &[];
    let mut definitions = 0usize;
    for (i, rec) in blocks.iter().enumerate() {
        if rec[0] != (0, "BLOCK") {
            continue;
        }
        let head = strip_groups(&rec[..entity_end(rec)])?;
        let names = || head.iter().filter(|p| p.0 == 2).map(|p| p.1);
        let populated = blocks.get(i + 1).is_some_and(|r| r[0] != (0, "ENDBLK"));
        let model = |name: &str| name.eq_ignore_ascii_case("*Model_Space");
        let unnamed = names().next_back().is_none_or(str::is_empty);
        let legacy = names().any(|n| n.eq_ignore_ascii_case("$Model_Space"));
        if populated && (unnamed || legacy) {
            return Err(CadError::Compatibility);
        }
        if !names().any(model) {
            continue;
        }
        if !names().all(model) {
            return Err(CadError::Compatibility);
        }
        definitions += 1;
        let rest = &blocks[i + 1..];
        let end = rest
            .iter()
            .position(|r| matches!(r[0].1, "BLOCK" | "ENDBLK"))
            .filter(|&n| rest[n][0] == (0, "ENDBLK"))
            .ok_or(CadError::Compatibility)?;
        if end > 0 {
            found = &rest[..end];
        }
    }
    if !found.is_empty() && definitions > 1 {
        return Err(CadError::Compatibility);
    }
    Ok(found)
}

/// Model-space rows of the `*Model_Space` definition. Qualified only where the
/// record already agrees with its container (explicit unique canonical handle,
/// model-space owner, no paper or foreign layout marker) and is not part of a
/// compound entity; ownership repair and handle reassignment are not ported.
fn model_block_entities<'a>(
    defined: &[&'a Tags<'a>],
    owners: (Option<&str>, Option<&str>),
    db: &Db,
    (blocks, objects): (&[&'a Tags<'a>], &[&'a Tags<'a>]),
    limits: &Limits,
) -> Result<Vec<Entity<'a>>> {
    let model_owner = owners.0.ok_or(CadError::Compatibility)?;
    let mut out = Vec::new();
    let mut handles = HashSet::new();
    let mut ticks = 0usize;
    // Rows beyond the entity limit are never mapped.
    for &full in defined.iter().take(MAX_ENTITIES + 1) {
        limits.tick(&mut ticks)?;
        let rec = &full[..entity_end(full)];
        let kind = rec[0].1;
        if !REGISTERED.contains(&kind)
            || matches!(
                kind,
                "ATTRIB" | "POLYLINE" | "VERTEX" | "SEQEND" | "VIEWPORT"
            )
            || (kind == "INSERT" && integer(rec, 66, 0)? != 0)
        {
            return Err(CadError::Compatibility);
        }
        let plain = without_annotations(rec)?;
        let (handle, owner) = base_identity(&plain, 5);
        let handle = handle.ok_or(CadError::Compatibility)?;
        let value = py_int(handle, 16)?.ok_or(CadError::Compatibility)?;
        if value < 1
            || format!("{value:X}") != handle
            || !handles.insert(value)
            || owner != Some(model_owner)
        {
            return Err(CadError::Compatibility);
        }
        for &(code, value) in &plain {
            if (code == 67 && integer_tag(value)? != 0)
                || (code == 410 && !value.eq_ignore_ascii_case("Model"))
            {
                return Err(CadError::Compatibility);
            }
        }
        let cut = rec.len() < full.len();
        let mut entity = graphic(rec, cut, &plain, handle.to_owned(), owner, owners)?
            .ok_or(CadError::Compatibility)?;
        entity.model_block = true;
        out.push(entity);
    }
    // ENTITIES (including generated handles) and TABLES are already bound.
    for used in &db.used {
        if py_int(used, 16)?.is_some_and(|v| handles.contains(&v)) {
            return Err(CadError::Compatibility);
        }
    }
    // A BLOCKS record without handle would consume a generated one, and a
    // repeated handle would be reassigned; neither is reproduced here.
    let mut seen = 0usize;
    for (in_blocks, rec) in blocks
        .iter()
        .map(|r| (true, r))
        .chain(objects.iter().map(|r| (false, r)))
    {
        limits.tick(&mut ticks)?;
        match base_identity(&strip_groups(&rec[..entity_end(rec)])?, 5).0 {
            Some(h) => {
                if py_int(h, 16)?.is_some_and(|v| handles.contains(&v)) {
                    seen += 1;
                }
            }
            None if in_blocks => return Err(CadError::Compatibility),
            None => {}
        }
    }
    if seen != handles.len() {
        return Err(CadError::Compatibility);
    }
    Ok(out)
}

/// Whether tag `i` lies between the first `100` marker and the next one.
fn in_entity_class(plain: &[(u16, &str)], i: usize) -> bool {
    let marker = plain.iter().position(|p| p.0 == 100);
    let end = marker
        .and_then(|m| {
            plain[m + 1..]
                .iter()
                .position(|p| p.0 == 100)
                .map(|n| m + 1 + n)
        })
        .unwrap_or(plain.len());
    marker.is_some_and(|m| i > m && i < end)
}

/// `EntitySection._build` fallback when the owner does not name a layout: the
/// `paperspace` attribute, which the loaders fill differently. A flag we cannot
/// attribute to one subclass defers.
fn paper_flag(plain: &[(u16, &str)], simple: bool, unknown: bool) -> Result<bool> {
    let flags: Vec<usize> = (0..plain.len()).filter(|&i| plain[i].0 == 67).collect();
    let value = |i: usize| Ok(integer_tag(plain[i].1)? != 0);
    if simple {
        return flags.last().map_or(Ok(false), |&i| value(i));
    }
    if flags.iter().any(|&i| !in_entity_class(plain, i)) || (!unknown && flags.len() > 1) {
        return Err(CadError::Compatibility);
    }
    // DXFTagStorage keeps the first `67` of AcDbEntity; other loaders the last.
    let pick = if unknown { flags.first() } else { flags.last() };
    pick.map_or(Ok(false), |&i| value(i))
}

/// ezdxf's ExtendedTags ends the class data at the first XDATA marker (`1001`)
/// or embedded object marker (`101`, "Embedded Object"); everything after it
/// (including `100` subclass markers and geometry codes) belongs to XDATA or
/// the embedded object and is never read by the supported loaders
/// (ezdxf/lldxf/extendedtags.py, probed with ezdxf 1.4.5; UNVERIFIED in Rust).
fn entity_end(rec: &Tags<'_>) -> usize {
    rec.iter()
        .position(|&(code, value)| code == 1001 || (code == 101 && value == "Embedded Object"))
        .unwrap_or(rec.len())
}

/// Every `102 {NAME ... 102 }` group removed, whatever it holds (TABLES
/// records only need their handle); an unclosed group defers.
fn strip_groups<'a>(rec: &'a Tags<'a>) -> Result<Vec<(u16, &'a str)>> {
    let mut plain = Vec::with_capacity(rec.len());
    let mut group = false;
    for &(code, value) in rec {
        match (group, code) {
            (false, 102) if value.starts_with('{') => group = true,
            (true, 102) if value.ends_with('}') => group = false,
            (true, _) => {}
            (false, _) => plain.push((code, value)),
        }
    }
    if group {
        return Err(CadError::Compatibility);
    }
    Ok(plain)
}

/// Kinds loaded by `simple_dxfattribs_loader` (all subclasses, last value wins).
const SIMPLE: &[&str] = &[
    "POINT", "LINE", "CIRCLE", "ARC", "INSERT", "POLYLINE", "VERTEX", "SEQEND", "SOLID", "TRACE",
    "3DFACE", "TEXT", "ELLIPSE", "SHAPE",
];

/// Every class in ezdxf 1.4.5 `factory.ENTITY_CLASSES`; any other type is a
/// DXFTagStorage whose DXFATTRIBS have no `layer`.
const REGISTERED: &[&str] = &[
    "3DFACE",
    "3DSOLID",
    "ACAD_PROXY_ENTITY",
    "ACAD_TABLE",
    "ACDBDICTIONARYWDFLT",
    "ACDBPLACEHOLDER",
    "APPID",
    "ARC",
    "ARC_DIMENSION",
    "ATTDEF",
    "ATTRIB",
    "BLOCK",
    "BLOCK_RECORD",
    "BODY",
    "CIRCLE",
    "CLASS",
    "DGNDEFINITION",
    "DGNUNDERLAY",
    "DICTIONARY",
    "DICTIONARYVAR",
    "DIMENSION",
    "DIMSTYLE",
    "DWFDEFINITION",
    "DWFUNDERLAY",
    "ELLIPSE",
    "ENDBLK",
    "EXTRUDEDSURFACE",
    "FIELDLIST",
    "GEODATA",
    "GROUP",
    "HATCH",
    "HELIX",
    "IDBUFFER",
    "IMAGE",
    "IMAGEDEF",
    "IMAGEDEF_REACTOR",
    "INSERT",
    "LARGE_RADIAL_DIMENSION",
    "LAYER",
    "LAYER_FILTER",
    "LAYOUT",
    "LEADER",
    "LIGHT",
    "LINE",
    "LOFTEDSURFACE",
    "LTYPE",
    "LWPOLYLINE",
    "MATERIAL",
    "MESH",
    "MLEADER",
    "MLEADERSTYLE",
    "MLINE",
    "MLINESTYLE",
    "MPOLYGON",
    "MTEXT",
    "MULTILEADER",
    "OLE2FRAME",
    "PDFDEFINITION",
    "PDFREFERENCE",
    "PDFUNDERLAY",
    "PLANESURFACE",
    "PLOTSETTINGS",
    "POINT",
    "POLYLINE",
    "RASTERVARIABLES",
    "RAY",
    "REGION",
    "REVOLVEDSURFACE",
    "SEQEND",
    "SHAPE",
    "SOLID",
    "SORTENTSTABLE",
    "SPATIAL_FILTER",
    "SPLINE",
    "STYLE",
    "SUN",
    "SURFACE",
    "SWEPTSURFACE",
    "TABLE",
    "TEXT",
    "TOLERANCE",
    "TRACE",
    "UCS",
    "VBA_PROJECT",
    "VERTEX",
    "VIEW",
    "VIEWPORT",
    "VISUALSTYLE",
    "VPORT",
    "WIPEOUT",
    "WIPEOUTVARIABLES",
    "XLINE",
    "XRECORD",
];

/// Entity tags without `102 {NAME ... 102 }` application groups (reactor
/// and extension-dictionary pointers, never geometry or ownership). Unknown
/// group content or nesting stays with the reference decoder.
fn without_annotations<'a>(rec: &'a Tags<'a>) -> Result<Vec<(u16, &'a str)>> {
    let mut plain = Vec::with_capacity(rec.len());
    let mut group = false;
    let mut subclass = false;
    for &(code, value) in rec {
        subclass |= code == 100;
        match (group, code) {
            // ezdxf reads application groups only in the base class; later ones
            // stay ordinary tags and are not modelled.
            (false, 102) if subclass => return Err(CadError::Compatibility),
            (false, 102) if value.starts_with('{') && value.len() > 1 => group = true,
            (true, 102) if value == "}" => group = false,
            (true, 330 | 360) => {}
            (true, _) | (false, 101 | 102) => return Err(CadError::Compatibility),
            (false, _) => plain.push((code, value)),
        }
    }
    if group {
        return Err(CadError::Compatibility);
    }
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal R2010 drawing whose model space block record has handle 1F.
    fn drawing(entities: &str) -> String {
        let mut text = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n0\nENDSEC\n\
             0\nSECTION\n2\nTABLES\n0\nBLOCK_RECORD\n5\n1F\n2\n*Model_Space\n\
             0\nBLOCK_RECORD\n5\n1B\n2\n*Paper_Space\n0\nENDSEC\n\
             0\nSECTION\n2\nENTITIES\n",
        );
        text.push_str(entities);
        text.push_str("0\nENDSEC\n0\nEOF\n");
        text
    }

    fn kinds(entities: &str) -> Result<Vec<(String, String)>> {
        let text = drawing(entities);
        let tags = pairs(&text, &Limits::standard())?;
        let doc = read(&tags, &Limits::standard())?;
        Ok(doc
            .entities
            .iter()
            .map(|e| (e.kind.to_owned(), e.layer.to_owned()))
            .collect())
    }

    const LINE: &str = "0\nLINE\n5\nA1\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                        10\n0\n20\n0\n11\n1\n21\n1\n";

    #[test]
    fn compound_owners_collapse_and_annotations_are_skipped() {
        let poly = "0\nPOLYLINE\n5\nB1\n100\nAcDbEntity\n8\nP\n100\nAcDb2dPolyline\n66\n1\n\
                    0\nVERTEX\n5\nB2\n100\nAcDbEntity\n8\nP\n10\n0\n20\n0\n\
                    0\nVERTEX\n5\nB3\n100\nAcDbEntity\n8\nP\n10\n1\n20\n0\n\
                    0\nSEQEND\n5\nB4\n100\nAcDbEntity\n8\nP\n";
        let insert =
            "0\nINSERT\n5\nC1\n100\nAcDbEntity\n8\nI\n100\nAcDbBlockReference\n66\n1\n2\nB\n\
                      0\nATTRIB\n5\nC2\n100\nAcDbEntity\n8\nI\n\
                      0\nSEQEND\n5\nC3\n100\nAcDbEntity\n8\nI\n";
        // Reactor 330 is not an owner; XDATA trails the entity.
        let annotated = "0\nLINE\n5\nD1\n102\n{ACAD_REACTORS\n330\nFF\n102\n}\n\
                         102\n{ACAD_XDICTIONARY\n360\nFE\n102\n}\n330\n1F\n\
                         100\nAcDbEntity\n8\nA\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n\
                         1001\nAPP\n1010\n5\n1020\n6\n1030\n0\n";
        let all = format!("{LINE}{poly}{insert}{annotated}");
        let got = kinds(&all).unwrap();
        let expected = [
            ("LINE", "L"),
            ("POLYLINE", "P"),
            ("INSERT", "I"),
            ("LINE", "A"),
        ];
        assert_eq!(
            got,
            expected.map(|(k, l)| (k.to_owned(), l.to_owned())).to_vec()
        );
    }

    /// Expected values come from ezdxf 1.4.5 probes:
    /// owner handle wins over the `67` flag, unowned/unknown-owner entities
    /// follow the flag, and paper-space entities are not in model space.
    #[test]
    fn paper_space_entities_are_skipped_like_ezdxf_modelspace() {
        let line = |handle: &str, owner: &str, flag: &str| {
            format!(
                "0\nLINE\n5\n{handle}\n{owner}100\nAcDbEntity\n{flag}8\nL{handle}\n\
                 100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n"
            )
        };
        let viewport = "0\nVIEWPORT\n5\nC4\n330\n1B\n100\nAcDbEntity\n67\n1\n410\nLayout1\n8\n0\n\
                        100\nAcDbViewport\n10\n0\n20\n0\n";
        let all = format!(
            "{}{}{}{}{}{}{viewport}",
            line("A1", "", ""),
            line("A2", "330\n1B\n", "67\n1\n410\nLayout1\n"),
            line("A3", "330\n1F\n", "67\n1\n"),
            line("A4", "330\n1B\n", ""),
            line("A5", "", "67\n1\n"),
            line("A6", "", ""),
        );
        let layers: Vec<_> = kinds(&all).unwrap().into_iter().map(|e| e.1).collect();
        assert_eq!(layers, ["LA1", "LA3", "LA6"]);
        // ezdxf semantics (probes): the first 330 after the handle decides, the last 67
        // wins for simple loaders, an owner after the subclass marker is not read, and
        // duplicate handles are tolerated.
        let rows = |text: String| kinds(&text).unwrap().len();
        assert_eq!(rows(line("B1", "330\n1B\n330\n1F\n", "")), 0);
        assert_eq!(rows(line("B1", "", "67\n0\n67\n1\n")), 0);
        assert_eq!(rows(line("B1", "", "67\n1\n67\n0\n")), 1);
        assert_eq!(
            rows("0\nLINE\n5\nB1\n100\nAcDbEntity\n330\n1B\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n".to_owned()),
            1
        );
        assert_eq!(
            rows(format!(
                "{}{}",
                line("B1", "", ""),
                line("B1", "330\n1B\n", "")
            )),
            1
        );
        assert_eq!(
            rows(format!("{}{}", line("B1", "", ""), line("B1", "", ""))),
            2
        );
    }

    /// UNVERIFIED (not run). Handles follow Python int(text, 16) and missing
    /// handles are generated from $HANDSEED; a bad handle is INVALID_DXF.
    #[test]
    fn handles_follow_python_int_and_the_handle_seed() {
        let line = |handle: &str| {
            format!(
                "0\nLINE\n{handle}330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n"
            )
        };
        let handles = |text: String| -> Result<Vec<String>> {
            let text = drawing(&text);
            let tags = pairs(&text, &Limits::standard())?;
            Ok(read(&tags, &Limits::standard())?
                .entities
                .into_iter()
                .map(|e| e.handle)
                .collect())
        };
        for ok in [" A1 ", "0x1F", "1_0", "-1", "00"] {
            assert_eq!(handles(line(&format!("5\n{ok}\n"))).unwrap(), [ok]);
        }
        for bad in ["", "0", "ZZZ", "1__0", "0x"] {
            match handles(line(&format!("5\n{bad}\n"))) {
                Err(CadError::Validation(code, message)) => {
                    assert_eq!(code, "INVALID_DXF");
                    assert_eq!(
                        message,
                        format!("invalid DXF document: Invalid handle {bad}.")
                    );
                }
                other => panic!("{bad:?} {other:?}"),
            }
        }
        // No $HANDSEED: numbering starts at 1 and skips handles already taken (1F, 1B).
        assert_eq!(
            handles(format!("{}{}", line("5\n1\n"), line(""))).unwrap(),
            ["1", "2"]
        );
        assert_eq!(handles(line("")).unwrap(), ["1"]);
    }

    /// UNVERIFIED (not run). Structure errors carry ezdxf's messages, tags
    /// outside sections are ignored and CR bytes stay in the values.
    #[test]
    fn structure_errors_and_line_endings_follow_ezdxf() {
        let message = |text: &str| match pairs(text, &Limits::standard())
            .and_then(|t| read(&t, &Limits::standard()).map(|_| ()))
        {
            Err(CadError::Validation("INVALID_DXF", m)) => m,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            message("0\nSECTION\n2\nHEADER\n0\nSECTION\n2\nENTITIES\n"),
            "invalid DXF document: DXFStructureError: missing ENDSEC tag."
        );
        assert_eq!(
            message("0\nENDSEC\n0\nEOF\n"),
            "invalid DXF document: DXFStructureError: found ENDSEC tag without previous SECTION tag."
        );
        assert_eq!(
            message("0\nSECTION\n0\nENDSEC\n0\nEOF\n"),
            "invalid DXF document: DXFStructureError: missing required section NAME tag (2, name) at start of section."
        );
        assert_eq!(
            message("0\nSECTION\n2\nHEADER\n0\nENDSEC\n"),
            "invalid DXF document: DXFStructureError: missing EOF tag."
        );
        // A CRLF file keeps the CR in every value, so no section name matches
        // and the reference loads an empty R12 document (version unsupported).
        let crlf = drawing(LINE).replace('\n', "\r\n");
        let tags = pairs(&crlf, &Limits::standard()).unwrap();
        let doc = read(&tags, &Limits::standard()).unwrap();
        assert_eq!(doc.version, "AC1009");
        assert!(doc.entities.is_empty());
        // A header without $ACADVER in an LF file is not that case: it defers.
        let text = drawing("").replace("9\n$ACADVER\n1\nAC1024\n", "");
        let tags = pairs(&text, &Limits::standard()).unwrap();
        assert!(matches!(
            read(&tags, &Limits::standard()),
            Err(CadError::Compatibility)
        ));
    }

    #[test]
    fn tag_compiler_checks_decimals_and_required_point_components() {
        let limits = Limits::standard();
        let run = |extra: &str| {
            let text = drawing(extra);
            let tags = pairs(&text, &limits).unwrap();
            read(&tags, &limits).map(|d| d.entities.len())
        };
        let ok = "0\nLINE\n5\nA1\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                  10\n 1.5e-3\n20\n-.5\n30\n0.\n11\n1\n21\n1\n40\n1\n70\n 3 \n310\nAB01\n";
        assert_eq!(run(ok).unwrap(), 1);
        assert_eq!(run(&ok.replace("70\n 3 \n", "70\n3.5\n")).unwrap(), 1);
        for (bad, diagnostic) in [
            ("40\nabc\n", "Invalid tag (code=40, value=\"abc\")"),
            ("10\n1\n40\n2\n", "Missing required y coordinate"),
            ("10\n1\n", "Missing required y coordinate"),
        ] {
            let record = format!("{ok}{bad}");
            match run(&record) {
                Err(CadError::Validation("INVALID_DXF", message)) => {
                    assert!(message.starts_with(&format!("invalid DXF document: {diagnostic}")));
                }
                result => panic!("{result:?}"),
            }
        }
        for bad in [
            "70\n\n",
            "40\n1_0\n",
            "40\nnan\n",
            "310\nABC\n",
            "10\n1\n20\nx\n",
        ] {
            let rec = format!("0\nLINE\n5\nA1\n330\n1F\n100\nAcDbEntity\n8\nL\n{bad}");
            assert!(matches!(run(&rec), Err(CadError::Compatibility)), "{bad:?}");
        }
    }

    /// Model, tolerance and annotation kinds are unsupported rows with the
    /// AcDbEntity layer and the exact class chain ezdxf 1.4.5 writes.
    #[test]
    fn more_graphic_kinds_are_unsupported_rows() {
        let chains: [(&str, &[&str]); 18] = [
            ("3DSOLID", &["AcDbModelerGeometry", "AcDb3dSolid"]),
            ("REGION", &["AcDbModelerGeometry"]),
            ("BODY", &["AcDbModelerGeometry"]),
            ("SURFACE", &["AcDbModelerGeometry", "AcDbSurface"]),
            ("PLANESURFACE", &["AcDbModelerGeometry", "AcDbSurface"]),
            (
                "EXTRUDEDSURFACE",
                &["AcDbModelerGeometry", "AcDbSurface", "AcDbExtrudedSurface"],
            ),
            (
                "LOFTEDSURFACE",
                &["AcDbModelerGeometry", "AcDbSurface", "AcDbLoftedSurface"],
            ),
            (
                "REVOLVEDSURFACE",
                &["AcDbModelerGeometry", "AcDbSurface", "AcDbRevolvedSurface"],
            ),
            (
                "SWEPTSURFACE",
                &["AcDbModelerGeometry", "AcDbSurface", "AcDbSweptSurface"],
            ),
            ("TOLERANCE", &["AcDbFcf"]),
            ("LIGHT", &["AcDbLight"]),
            ("SHAPE", &["AcDbShape"]),
            ("OLE2FRAME", &[]),
            ("ACAD_PROXY_ENTITY", &[]),
            ("ARC_DIMENSION", &["AcDbDimension", "AcDbArcDimension"]),
            (
                "LARGE_RADIAL_DIMENSION",
                &["AcDbDimension", "AcDbRadialDimensionLarge"],
            ),
            ("MPOLYGON", &["AcDbMPolygon"]),
            ("HELIX", &["AcDbSpline", "AcDbHelix"]),
        ];
        for (kind, rest) in chains {
            let tail: String = rest.iter().map(|c| format!("100\n{c}\n70\n1\n")).collect();
            let rec = |entity: &str, tail: &str| {
                format!("0\n{kind}\n5\nF1\n330\n1F\n100\nAcDbEntity\n{entity}{tail}")
            };
            let got = kinds(&rec("8\nS\n", &tail)).unwrap();
            assert_eq!(got, [(kind.to_owned(), "S".to_owned())], "{kind}");
            // Other or missing subclasses defer. Verify layer recovery for
            // TOLERANCE separately alongside the other graphics loaders.
            let other = format!("{tail}100\nAcDbOther\n");
            let mut bad = vec![rec("8\nS\n", &other)];
            if !rest.is_empty() {
                bad.push(rec("8\nS\n", ""));
                if !matches!(kind, "SHAPE" | "TOLERANCE") {
                    bad.push(rec("", &format!("{tail}8\nS\n")));
                }
            }
            for text in bad {
                assert!(
                    matches!(kinds(&text), Err(CadError::Compatibility)),
                    "{text:?}"
                );
            }
        }
        for kind in ["MULTILEADER", "MLEADER", "ACAD_TABLE", "HELIX"] {
            let rec = format!("0\n{kind}\n5\nF1\n330\n1F\n100\nAcDbEntity\n8\nS\n");
            assert!(
                matches!(kinds(&rec), Err(CadError::Compatibility)),
                "{kind}"
            );
        }
    }

    /// UNVERIFIED (not run). Annotation kinds with the class chain ezdxf writes
    /// are unsupported rows (repeated vertex codes allowed); other chains defer.
    #[test]
    fn annotation_kinds_with_known_class_chains_are_unsupported_rows() {
        let rec = |kind: &str, chain: &str| {
            format!(
                "0\n{kind}\n5\nF1\n330\n1F\n100\nAcDbEntity\n8\nN\n{chain}14\n0\n24\n0\n14\n1\n24\n1\n"
            )
        };
        let ok = format!(
            "{}{}{}{}",
            rec("IMAGE", "100\nAcDbRasterImage\n"),
            rec("WIPEOUT", "100\nAcDbWipeout\n").replace("F1", "F2"),
            rec("LEADER", "100\nAcDbLeader\n").replace("F1", "F3"),
            rec("MLINE", "100\nAcDbMline\n").replace("F1", "F4"),
        );
        let got = kinds(&ok).unwrap();
        assert_eq!(
            got.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
            ["IMAGE", "WIPEOUT", "LEADER", "MLINE"]
        );
        for bad in [
            rec("IMAGE", "100\nAcDbSomethingElse\n"),
            rec("LEADER", ""),
            rec("MLINE", "100\nAcDbMline\n100\nAcDbExtra\n"),
        ] {
            assert!(matches!(kinds(&bad), Err(CadError::Compatibility)), "{bad}");
        }
    }

    /// UNVERIFIED (not run). Expected values come from ezdxf 1.4.5 probes:
    /// orphan VERTEX/SEQEND are ordinary rows, a compound open at ENDSEC is
    /// accepted, and a wrong child record raises the linker's structure error.
    #[test]
    fn orphan_and_unterminated_sub_records_follow_ezdxf_linker() {
        let orphans = "0\nVERTEX\n5\nE1\n330\n1F\n100\nAcDbEntity\n8\nV\n10\n1\n20\n2\n\
                       0\nSEQEND\n5\nE2\n330\n1F\n100\nAcDbEntity\n8\nS\n";
        let open_polyline = "0\nPOLYLINE\n5\nE3\n100\nAcDbEntity\n8\nP\n66\n1\n\
                             0\nVERTEX\n5\nE4\n100\nAcDbEntity\n8\nP\n10\n1\n20\n2\n";
        let open_insert = "0\nINSERT\n5\nE5\n100\nAcDbEntity\n8\nI\n66\n1\n";
        let got = kinds(&format!("{orphans}{open_polyline}")).unwrap();
        assert_eq!(
            got.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
            ["VERTEX", "SEQEND", "POLYLINE"]
        );
        assert_eq!(kinds(open_insert).unwrap().len(), 1);
        let wrong = format!("{open_polyline}{LINE}");
        match kinds(&wrong) {
            Err(CadError::Validation(code, message)) => {
                assert_eq!(code, "INVALID_DXF");
                assert_eq!(
                    message,
                    "invalid DXF document: Expected DXF entity LINE or SEQEND"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// Tags after XDATA or an embedded object are not visible to the entity loader.
    #[test]
    fn tags_after_xdata_or_embedded_object_are_not_entity_data() {
        let after_xdata = "0\nLINE\n5\nE1\n330\n1F\n100\nAcDbEntity\n8\nX\n\
                           100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n\
                           1001\nAPP\n1000\nv\n100\nAcDbLine\n10\n5\n20\n6\n11\n7\n21\n8\n";
        let after_embedded = "0\nLINE\n5\nE2\n330\n1F\n100\nAcDbEntity\n8\nY\n100\nAcDbLine\n\
                              10\n0\n20\n0\n11\n1\n21\n1\n101\nEmbedded Object\n70\n1\n";
        let lost = "0\nLINE\n5\nE3\n330\n1F\n100\nAcDbEntity\n8\nX\n1001\nAPP\n1000\nv\n\
                    100\nAcDbLine\n10\n5\n20\n6\n11\n7\n21\n8\n";
        let text = drawing(&format!("{after_xdata}{after_embedded}{lost}"));
        let tags = pairs(&text, &Limits::standard()).unwrap();
        let doc = read(&tags, &Limits::standard()).unwrap();
        assert_eq!(doc.entities.len(), 3);
        assert_eq!(attr(doc.entities[0].tags, 10), Some("0"));
        assert_eq!(attr(doc.entities[0].tags, 8), Some("X"));
        assert_eq!(attr(doc.entities[1].tags, 11), Some("1"));
        assert!(attr(doc.entities[1].tags, 70).is_none());
        assert!(attr(doc.entities[2].tags, 10).is_none());
        assert!(attr(doc.entities[2].tags, 11).is_none());
    }

    fn code(result: Result<()>) -> &'static str {
        match result {
            Err(CadError::Validation(code, _)) => code,
            other => panic!("{other:?}"),
        }
    }
    fn run(text: &str, limits: &Limits) -> Result<()> {
        let tags = pairs(text, limits)?;
        read(&tags, limits).map(|_| ())
    }

    /// Simple loaders keep the last 8 and 67 across all subclasses. LWPOLYLINE
    /// and TOLERANCE give AcDbEntity precedence and can recover a missing layer.
    #[test]
    fn simple_kinds_take_the_last_graphic_attribute_across_subclasses() {
        let line = |ent: &str, sub: &str, base: &str| {
            format!(
                "0\nLINE\n5\nA1\n{base}100\nAcDbEntity\n{ent}100\nAcDbLine\n{sub}\
                 10\n0\n20\n0\n11\n1\n21\n1\n"
            )
        };
        let layers = |text: String| -> Vec<String> {
            kinds(&text).unwrap().into_iter().map(|e| e.1).collect()
        };
        assert_eq!(layers(line("8\nA\n", "8\nB\n", "")), ["B"]);
        assert_eq!(layers(line("8\nA\n", "", "8\nZ\n")), ["A"]);
        assert_eq!(layers(line("", "", "8\nZ\n")), ["Z"]);
        // No owner: the paperspace flag decides, again the last one.
        assert!(layers(line("8\nA\n67\n0\n", "67\n1\n", "")).is_empty());
        assert_eq!(layers(line("8\nA\n67\n1\n", "67\n0\n", "")), ["A"]);
        assert!(layers(line("8\nA\n", "", "67\n1\n")).is_empty());
        let lw = "0\nLWPOLYLINE\n5\nA2\n330\n1F\n100\nAcDbEntity\n8\nA\n100\nAcDbPolyline\n8\nB\n\
                  90\n2\n10\n0\n20\n0\n10\n1\n20\n1\n";
        assert_eq!(layers(lw.to_owned()), ["A"]);
        assert_eq!(
            layers(lw.replace("8\nA\n", "").replace("8\nB\n", "8\nB\n8\nC\n")),
            ["B"]
        );
        let tolerance = "0\nTOLERANCE\n5\nF1\n330\n1F\n100\nAcDbEntity\n100\nAcDbFcf\n8\nS\n";
        assert_eq!(layers(tolerance.to_owned()), ["S"]);
        assert_eq!(
            layers(tolerance.replace("AcDbEntity\n", "AcDbEntity\n8\nA\n")),
            ["A"]
        );
    }

    /// UNVERIFIED (not run). Probed with ezdxf 1.4.5: comments (999) are dropped
    /// by the tag loader; only a raw `EOF` value ends reading ("EOF\r" does not).
    #[test]
    fn comments_are_dropped_and_only_a_raw_eof_stops_reading() {
        let limits = Limits::standard();
        let tags = pairs("999\nhi\n9\n$ACADVER\n999\nx\n1\nAC1024\n", &limits).unwrap();
        assert_eq!(tags, [(9, "$ACADVER"), (1, "AC1024")]);
        assert_eq!(pairs("0\nEOF\n0\nSECTION\n", &limits).unwrap().len(), 1);
        let carriage = pairs("0\nEOF\r\n0\nSECTION\n", &limits).unwrap();
        assert_eq!(carriage, [(0, "EOF"), (0, "SECTION")]);
        match read(&carriage, &limits) {
            Err(CadError::Validation(_, m)) => assert!(m.ends_with("missing ENDSEC tag."), "{m}"),
            other => panic!("{:?}", other.map(|_| ())),
        }
        // A comment must not break the header scan.
        let text = drawing("").replace("9\n$ACADVER\n1\n", "9\n$ACADVER\n999\nc\n1\n");
        let tags = pairs(&text, &limits).unwrap();
        assert_eq!(read(&tags, &limits).unwrap().version, "AC1024");
    }

    /// UNVERIFIED (not run). ezdxf binds ENTITIES before BLOCKS and OBJECTS
    /// (probed: a generated handle may equal a BLOCKS handle), then fails on a
    /// bad BLOCKS/OBJECTS handle and on a broken compound inside BLOCKS before the
    /// ENTITIES linker runs.
    #[test]
    fn blocks_and_objects_do_not_consume_handles_but_can_fail_the_load() {
        let with = |blocks: &str, objects: &str| {
            drawing(LINE_NO_HANDLE).replace(
                "0\nENDSEC\n0\nEOF\n",
                &format!(
                    "0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n\
                     0\nSECTION\n2\nOBJECTS\n{objects}0\nENDSEC\n0\nEOF\n"
                ),
            )
        };
        let limits = Limits::standard();
        let ok = with(
            "0\nBLOCK\n5\n1\n2\nB\n0\nENDBLK\n5\n2\n",
            "0\nDICTIONARY\n5\nC\n",
        );
        let tags = pairs(&ok, &limits).unwrap();
        assert_eq!(read(&tags, &limits).unwrap().entities[0].handle, "1");
        let bad_block = with("0\nBLOCK\n5\nZZ\n2\nB\n", "");
        assert_eq!(
            match run(&bad_block, &limits) {
                Err(CadError::Validation(_, m)) => m,
                other => panic!("{other:?}"),
            },
            "invalid DXF document: Invalid handle ZZ."
        );
        let bad_object = with("", "0\nDICTIONARY\n5\n0\n");
        assert_eq!(code(run(&bad_object, &limits)), "INVALID_DXF");
        let broken = with(
            "0\nBLOCK\n5\nB1\n2\nB\n0\nPOLYLINE\n5\nB2\n66\n1\n0\nENDBLK\n5\nB3\n",
            "",
        );
        match run(&broken, &limits) {
            Err(CadError::Validation(_, m)) => {
                assert_eq!(
                    m,
                    "invalid DXF document: Expected DXF entity ENDBLK or SEQEND"
                )
            }
            other => panic!("{other:?}"),
        }
    }

    const LINE_NO_HANDLE: &str = "0\nLINE\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                                  10\n0\n20\n0\n11\n1\n21\n1\n";

    /// Registered classes without a verified loader defer. CLASS and
    /// DXFTagStorage rows both lack a layer, through distinct loaders.
    /// `REGISTERED` is the ezdxf 1.4.5 factory table.
    #[test]
    fn registered_names_follow_the_ezdxf_factory() {
        assert_eq!(REGISTERED.len(), 93);
        let mut sorted = REGISTERED.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, REGISTERED);
        let named_table = "0\nTABLE\n5\nF1\n2\nLAYER\n100\nAcDbSymbolTable\n70\n0\n";
        assert!(matches!(kinds(named_table), Err(CadError::Compatibility)));
        let unnamed_table = named_table.replace("2\nLAYER\n", "");
        let Err(CadError::Validation(code, message)) = kinds(&unnamed_table) else {
            panic!("expected the table loader to reject an absent base-class name");
        };
        assert_eq!(
            (code, message.as_str()),
            ("INVALID_DXF", "invalid DXF document: 2")
        );
        let unknown = "0\nFOO\n5\nF1\n100\nAcDbEntity\n8\nX\n";
        let class = "0\nCLASS\n5\nZZ\n330\n1E\n100\nAcDbEntity\n8\nX\n67\n1\n";
        let tags_text = drawing(&format!("{unknown}{class}"));
        let tags = pairs(&tags_text, &Limits::standard()).unwrap();
        let doc = read(&tags, &Limits::standard()).unwrap();
        assert!(doc.entities.iter().all(|e| e.missing_layer));
        assert_eq!(doc.entities.len(), 2);
        assert_eq!(doc.entities[1].kind, "CLASS");
        assert!(doc.entities[1].handle.is_empty());
    }

    /// UNVERIFIED (not run). Application groups after the base class stay
    /// ordinary tags in ezdxf; that is not modelled.
    #[test]
    fn application_groups_after_the_base_class_defer() {
        let rec = "0\nLINE\n5\nE1\n330\n1F\n100\nAcDbEntity\n8\n0\n102\n{ACAD_REACTORS\n330\n1\n\
                   102\n}\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n";
        assert!(matches!(kinds(rec), Err(CadError::Compatibility)));
    }

    /// UNVERIFIED (not run). Each cap returns its stable 422 code.
    #[test]
    fn resource_caps_return_stable_codes() {
        let text = drawing(LINE_NO_HANDLE);
        let tight = |f: fn(&mut Limits)| {
            let mut l = Limits::standard();
            f(&mut l);
            l
        };
        assert_eq!(code(run(&text, &tight(|l| l.tags = 4))), "CAD_TAG_LIMIT");
        assert_eq!(
            code(run(&text, &tight(|l| l.entity_tags = 5))),
            "CAD_ENTITY_TAG_LIMIT"
        );
        assert_eq!(
            code(run(&text, &tight(|l| l.retained = 100))),
            "CAD_RETAINED_LIMIT"
        );
        let expired = tight(|l| l.deadline = Instant::now());
        assert_eq!(code(run(&text, &expired)), "CAD_PARSE_DEADLINE");
        let poly = "0\nPOLYLINE\n5\nB1\n100\nAcDbEntity\n8\nP\n66\n1\n\
                    0\nVERTEX\n5\nB2\n10\n0\n20\n0\n0\nVERTEX\n5\nB3\n10\n1\n20\n0\n\
                    0\nVERTEX\n5\nB4\n10\n2\n20\n0\n0\nSEQEND\n5\nB5\n";
        assert_eq!(
            code(run(&drawing(poly), &tight(|l| l.children = 2))),
            "CAD_VERTEX_LIMIT"
        );
        assert!(run(&drawing(poly), &Limits::standard()).is_ok());
    }

    /// UNVERIFIED (not run). Entities beyond the reference limit are not kept:
    /// the 10 001st is, so the caller can raise CAD_ENTITY_LIMIT at its position.
    #[test]
    fn entities_are_retained_only_up_to_the_reference_limit() {
        let text = drawing(&LINE_NO_HANDLE.repeat(MAX_ENTITIES + 2));
        let limits = Limits::standard();
        let tags = pairs(&text, &limits).unwrap();
        assert_eq!(
            read(&tags, &limits).unwrap().entities.len(),
            MAX_ENTITIES + 1
        );
    }

    /// `drawing` plus a BLOCKS section.
    fn with_blocks(entities: &str, blocks: &str) -> String {
        drawing(entities).replace(
            "0\nENDSEC\n0\nEOF\n",
            &format!("0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n0\nEOF\n"),
        )
    }
    fn model_block(records: &str) -> String {
        format!("0\nBLOCK\n5\n20\n2\n*Model_Space\n{records}0\nENDBLK\n5\n21\n")
    }
    const BLOCK_LINE: &str = "0\nLINE\n5\nF2\n330\n1F\n100\nAcDbEntity\n8\nB\n100\nAcDbLine\n\
                              10\n0\n20\n0\n11\n2\n21\n2\n";

    /// UNVERIFIED (not run). The pinned reference numbers `*Model_Space` block
    /// records before ENTITIES (oracle cases `model-block-*`).
    #[test]
    fn model_space_block_records_precede_entities() {
        let rows = |text: String| {
            let limits = Limits::standard();
            let tags = pairs(&text, &limits).unwrap();
            read(&tags, &limits)
                .unwrap()
                .entities
                .into_iter()
                .map(|e| (e.handle, e.layer.to_owned(), e.model_block))
                .collect::<Vec<_>>()
        };
        let row = |h: &str, l: &str, block| (h.to_owned(), l.to_owned(), block);
        assert_eq!(
            rows(with_blocks(LINE, &model_block(BLOCK_LINE))),
            [row("F2", "B", true), row("A1", "L", false)]
        );
        assert_eq!(
            rows(with_blocks("", &model_block(BLOCK_LINE))),
            [row("F2", "B", true)]
        );
        // An empty definition and other populated blocks add nothing.
        let other = "0\nBLOCK\n5\n30\n2\nMARK\n0\nLINE\n5\n31\n0\nENDBLK\n5\n32\n";
        assert_eq!(
            rows(with_blocks(LINE, &format!("{}{other}", model_block("")))),
            [row("A1", "L", false)]
        );
        // The entity limit applies to the combined model space.
        let text = with_blocks(&LINE.repeat(MAX_ENTITIES), &model_block(BLOCK_LINE));
        assert_eq!(rows(text).len(), MAX_ENTITIES + 1);
    }

    /// UNVERIFIED (not run). Anything that would need ownership repair, handle
    /// assignment or compound linking inside the definition defers.
    #[test]
    fn unproven_model_space_blocks_stay_with_the_reference_decoder() {
        let good = model_block(BLOCK_LINE);
        let cases = [
            model_block(&BLOCK_LINE.replace("330\n1F\n", "330\n1B\n")),
            model_block(&BLOCK_LINE.replace("330\n1F\n", "")),
            model_block(&BLOCK_LINE.replace("5\nF2\n", "")),
            model_block(&BLOCK_LINE.replace("5\nF2\n", "5\nf2\n")),
            // Collides with the ENTITIES line, or with another block record.
            model_block(&BLOCK_LINE.replace("F2", "A1")),
            model_block(&BLOCK_LINE.replace("F2", "20")),
            model_block(&format!("{BLOCK_LINE}{BLOCK_LINE}")),
            model_block(&BLOCK_LINE.replace("8\nB\n", "8\nB\n67\n1\n")),
            model_block(&BLOCK_LINE.replace("8\nB\n", "8\nB\n410\nLayout1\n")),
            model_block("0\nVERTEX\n5\nF3\n330\n1F\n100\nAcDbEntity\n8\nV\n"),
            model_block("0\nFOO\n5\nF3\n330\n1F\n100\nAcDbEntity\n8\nV\n"),
            good.replace("0\nENDBLK\n5\n21\n", ""),
            good.replace("0\nENDBLK\n5\n21\n", "0\nENDBLK\n"),
            good.replace("*Model_Space", "$Model_Space"),
            good.replace("2\n*Model_Space\n", ""),
            format!("{good}{}", model_block("")),
        ];
        for blocks in cases {
            assert!(
                matches!(
                    run(&with_blocks(LINE, &blocks), &Limits::standard()),
                    Err(CadError::Compatibility)
                ),
                "{blocks}"
            );
        }
    }

    #[test]
    fn malformed_structures_stay_with_the_reference_decoder() {
        let cases = [
            // Unknown content inside a group; nested and unclosed groups.
            "0\nLINE\n5\nE1\n102\n{X\n10\n0\n20\n0\n102\n}\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            "0\nLINE\n5\nE1\n102\n{X\n102\n{Y\n102\n}\n102\n}\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            "0\nLINE\n5\nE1\n102\n{X\n330\n1\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            "0\nLINE\n5\nE1\n101\nEmbedded Object\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            // A loader with kind-specific recovery rules and a repeated layer.
            "0\nHATCH\n5\nE1\n100\nAcDbEntity\n8\nA\n8\nB\n",
            // Kind not verified against the reference.
            "0\nIMAGE\n5\nE1\n100\nAcDbEntity\n8\n0\n",
        ];
        for case in cases {
            assert!(
                matches!(kinds(case), Err(CadError::Compatibility)),
                "{case}"
            );
        }
    }
}
