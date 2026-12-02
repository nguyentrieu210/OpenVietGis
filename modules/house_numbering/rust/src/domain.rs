//! Exact port of the pure rules in `modules/house_numbering/domain.py`.
//!
//! Inputs are already scoped to one route and measured in its projected CRS.
//! There is no database, identity or Core dependency here.

use std::collections::{BTreeSet, HashSet};

use crate::prefix::canonical_prefix;

/// User-actionable invalid or conflicting domain input (Python `DomainError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainError(pub String);

impl DomainError {
    fn new(message: &str) -> Self {
        Self(message.to_owned())
    }
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

const STATES: &[&str] = &[
    "old",
    "certificate",
    "cad",
    "survey",
    "proposed",
    "submitted",
    "approved",
    "reserved",
];

fn finite(value: f64, name: &str) -> Result<(), DomainError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(DomainError(format!("{name} must be a finite number")))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub version: String,
    pub left_odd: bool,
    pub suffix_style: String,
    pub max_distance: f64,
    pub authority: Option<String>,
}

impl Rule {
    pub fn new(
        version: &str,
        left_odd: bool,
        suffix_style: &str,
        max_distance: f64,
        authority: Option<&str>,
    ) -> Result<Self, DomainError> {
        if version.trim().is_empty() {
            return Err(DomainError::new("rule version required"));
        }
        if !matches!(suffix_style, "letters" | "dash") {
            return Err(DomainError::new("unknown numbering policy"));
        }
        finite(max_distance, "max_distance")?;
        if max_distance <= 0.0 {
            return Err(DomainError::new("max_distance must be positive"));
        }
        if authority.is_some_and(|value| value.trim().is_empty()) {
            return Err(DomainError::new("authority must be a nonempty reference"));
        }
        Ok(Self {
            version: version.to_owned(),
            left_odd,
            suffix_style: suffix_style.to_owned(),
            max_distance,
            authority: authority.map(str::to_owned),
        })
    }

    /// 1 when the side carries odd numbers, 0 for even.
    pub fn parity(&self, side: &str) -> Result<i64, DomainError> {
        match side {
            "left" => Ok(i64::from(self.left_odd)),
            "right" => Ok(i64::from(!self.left_odd)),
            _ => Err(DomainError::new("side must be left or right")),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub id: String,
    pub number: String,
    pub measure: f64,
    pub side: String,
    pub state: String,
}

impl Address {
    pub fn new(
        id: &str,
        number: &str,
        measure: f64,
        side: &str,
        state: &str,
    ) -> Result<Self, DomainError> {
        if id.trim().is_empty() {
            return Err(DomainError::new("address ID required"));
        }
        if number.trim().is_empty() {
            return Err(DomainError::new("number must preserve nonempty raw text"));
        }
        finite(measure, "measure")?;
        if measure < 0.0 || !matches!(side, "left" | "right") || !STATES.contains(&state) {
            return Err(DomainError::new("invalid address measure, side or state"));
        }
        Ok(Self {
            id: id.to_owned(),
            number: number.to_owned(),
            measure,
            side: side.to_owned(),
            state: state.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub number: Option<String>,
    pub reason: &'static str,
    pub rule_version: String,
}

fn letters_rank(suffix: &str) -> i64 {
    suffix
        .bytes()
        .fold(0, |n, letter| n * 26 + i64::from(letter - b'A') + 1)
}

fn rank_letters(mut rank: i64) -> String {
    let mut out = Vec::new();
    while rank > 0 {
        let rem = (rank - 1) % 26;
        rank = (rank - 1) / 26;
        out.push(b'A' + u8::try_from(rem).unwrap_or(0));
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Canonical `PREFIX/` or empty (Python `_prefix`).
pub fn route_prefix(prefix: &str) -> Result<String, DomainError> {
    if prefix.is_empty() {
        return Ok(String::new());
    }
    canonical_prefix(prefix)
        .map(|value| format!("{value}/"))
        .map_err(|_| DomainError::new("invalid alley prefix"))
}

/// Python `_parse`: `(base, rank)` of a raw number under the route prefix and style.
pub fn parse_number(number: &str, prefix: &str, style: &str) -> Option<(i64, i64)> {
    let rest = number.strip_prefix(prefix)?;
    let bytes = rest.as_bytes();
    if bytes.first().is_none_or(|b| !(b'1'..=b'9').contains(b)) {
        return None;
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    let base = &rest[..digits];
    let tail = &rest[digits..];
    let (letters, dash) = if tail.is_empty() {
        ("", "")
    } else if tail.bytes().all(|b| b.is_ascii_uppercase()) {
        (tail, "")
    } else if let Some(value) = tail.strip_prefix('-') {
        let vb = value.as_bytes();
        if vb.first().is_none_or(|b| !(b'1'..=b'9').contains(b))
            || !vb.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        ("", value)
    } else {
        return None;
    };
    if (!letters.is_empty() && style != "letters") || (!dash.is_empty() && style != "dash") {
        return None;
    }
    if base.len() > 12 || dash.len() > 9 || letters.len() > 6 {
        return None;
    }
    let rank = if !letters.is_empty() {
        letters_rank(letters)
    } else if !dash.is_empty() {
        dash.parse().ok()?
    } else {
        0
    };
    Some((base.parse().ok()?, rank))
}

pub fn format_number(base: i64, rank: i64, prefix: &str, style: &str) -> String {
    let suffix = if rank == 0 {
        String::new()
    } else if style == "letters" {
        rank_letters(rank)
    } else {
        format!("-{rank}")
    };
    format!("{prefix}{base}{suffix}")
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SuggestOptions<'a> {
    pub prefix: &'a str,
    pub distance: f64,
    pub existing_id: Option<&'a str>,
    pub batch_before_first: bool,
}

/// Port of `suggest_number`: propose a route-side number without modifying inputs.
pub fn suggest_number(
    addresses: &[Address],
    measure: f64,
    side: &str,
    rule: &Rule,
    options: SuggestOptions<'_>,
) -> Result<Suggestion, DomainError> {
    let parity = rule.parity(side)?;
    finite(measure, "measure")?;
    finite(options.distance, "distance")?;
    if measure < 0.0 || options.distance < 0.0 {
        return Err(DomainError::new("measure and distance must be nonnegative"));
    }
    let prefix = route_prefix(options.prefix)?;
    let ids: HashSet<&str> = addresses.iter().map(|row| row.id.as_str()).collect();
    if ids.len() != addresses.len() {
        return Err(DomainError::new("duplicate address ID"));
    }
    let result = |number: Option<String>, reason: &'static str| Suggestion {
        number,
        reason,
        rule_version: rule.version.clone(),
    };
    if let Some(existing_id) = options.existing_id {
        let existing = addresses
            .iter()
            .find(|row| row.id == existing_id)
            .ok_or_else(|| DomainError::new("unknown existing address ID"))?;
        return Ok(result(Some(existing.number.clone()), "existing_number"));
    }
    if options.distance > rule.max_distance {
        return Ok(result(None, "outside_route_distance"));
    }
    let mut anchors: Vec<&Address> = addresses
        .iter()
        .filter(|row| row.side == side && row.state != "reserved")
        .collect();
    anchors.sort_by(|a, b| {
        a.measure
            .partial_cmp(&b.measure)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut parsed: Vec<(&Address, (i64, i64))> = Vec::new();
    for row in anchors {
        match parse_number(&row.number, &prefix, &rule.suffix_style) {
            Some(value) if value.0 % 2 == parity => parsed.push((row, value)),
            _ => return Ok(result(None, "ambiguous_or_inconsistent_anchor")),
        }
    }
    for pair in parsed.windows(2) {
        let ((a, av), (b, bv)) = (&pair[0], &pair[1]);
        if a.measure >= b.measure || av >= bv {
            return Ok(result(None, "nonmonotonic_or_duplicate_anchor"));
        }
    }
    if parsed.iter().any(|(row, _)| row.measure == measure) {
        return Ok(result(None, "ambiguous_location"));
    }
    let previous = parsed
        .iter()
        .rev()
        .find(|(row, _)| row.measure < measure)
        .map(|(_, value)| *value);
    let following = parsed
        .iter()
        .find(|(row, _)| row.measure > measure)
        .map(|(_, value)| *value);
    let occupied: BTreeSet<&str> = addresses.iter().map(|row| row.number.as_str()).collect();
    let style = rule.suffix_style.as_str();
    let free_base = |start: i64, stop: Option<i64>| -> Option<String> {
        let mut candidate = start;
        for _ in 0..=occupied.len() {
            if candidate <= 0 || stop.is_some_and(|stop| candidate >= stop) {
                return None;
            }
            let number = format_number(candidate, 0, &prefix, style);
            if !occupied.contains(number.as_str()) {
                return Some(number);
            }
            candidate += 2;
        }
        None
    };
    let start = if parity == 1 { 1 } else { 2 };
    match (previous, following) {
        (None, None) => Ok(result(free_base(start, None), "empty_route_side")),
        (None, Some(following)) => {
            if options.batch_before_first {
                let number = free_base(start, Some(following.0));
                let reason = if number.is_some() {
                    "before_first"
                } else {
                    "no_number_before_first"
                };
                return Ok(result(number, reason));
            }
            let mut candidate = following.0 - 2;
            while candidate > 0 {
                let number = format_number(candidate, 0, &prefix, style);
                if !occupied.contains(number.as_str()) {
                    return Ok(result(Some(number), "before_first"));
                }
                candidate -= 2;
            }
            Ok(result(None, "no_number_before_first"))
        }
        (Some(previous), None) => Ok(result(free_base(previous.0 + 2, None), "after_last")),
        (Some(previous), Some(following)) => {
            if let Some(gap) = free_base(previous.0 + 2, Some(following.0)) {
                return Ok(result(Some(gap), "unused_gap"));
            }
            let mut rank = previous.1 + 1;
            for _ in 0..=occupied.len() {
                if (previous.0, rank) >= following {
                    return Ok(result(None, "no_slot_between_anchors"));
                }
                let number = format_number(previous.0, rank, &prefix, style);
                if !occupied.contains(number.as_str()) {
                    return Ok(result(Some(number), "subnumber"));
                }
                rank += 1;
            }
            Ok(result(None, "no_free_slot"))
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteLocation {
    pub measure: f64,
    pub distance: f64,
    pub side: Option<&'static str>,
    pub crs: String,
}

/// Port of `locate_on_route` in a caller-verified projected metre CRS.
pub fn locate_on_route(
    point: (f64, f64),
    vertices: &[(f64, f64)],
    crs: &str,
) -> Result<RouteLocation, DomainError> {
    if crs.trim().is_empty() {
        return Err(DomainError::new("verified projected CRS required"));
    }
    if vertices.len() < 2 {
        return Err(DomainError::new("route needs at least two vertices"));
    }
    for (x, y) in std::iter::once(&point).chain(vertices.iter()) {
        finite(*x, "x")?;
        finite(*y, "y")?;
    }
    let (px, py) = point;
    let mut best: Option<RouteLocation> = None;
    let mut cumulative = 0.0;
    for pair in vertices.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let length = dx.hypot(dy);
        if length <= 0.0 || !length.is_finite() {
            return Err(DomainError::new(
                "route contains invalid or repeated vertices",
            ));
        }
        let (unit_x, unit_y) = (dx / length, dy / length);
        let along = 0.0_f64.max(length.min((px - ax) * unit_x + (py - ay) * unit_y));
        let (qx, qy) = (ax + along * unit_x, ay + along * unit_y);
        let distance = (px - qx).hypot(py - qy);
        let cross = unit_x * (py - ay) - unit_y * (px - ax);
        let side = if cross.abs() <= 1e-8 {
            None
        } else if cross > 0.0 {
            Some("left")
        } else {
            Some("right")
        };
        let candidate = RouteLocation {
            measure: cumulative + along,
            distance,
            side,
            crs: crs.to_owned(),
        };
        best = match best {
            None => Some(candidate),
            Some(current) if distance < current.distance - 1e-8 => Some(candidate),
            Some(current)
                if (distance - current.distance).abs() <= 1e-8
                    && ((candidate.measure - current.measure).abs() > 1e-8
                        || candidate.side != current.side) =>
            {
                Some(RouteLocation {
                    side: None,
                    ..current
                })
            }
            keep => keep,
        };
        cumulative += length;
    }
    best.ok_or_else(|| DomainError::new("no usable route"))
}

/// Port of the `building_linked=False` branch of `classify_reconciliation`.
pub fn classify_unlinked_reconciliation(
    certificate: Option<&str>,
) -> Result<&'static str, DomainError> {
    if certificate.is_none_or(str::is_empty) {
        return Err(DomainError::new(
            "unmatched case requires certificate evidence",
        ));
    }
    Ok("certificate_unmatched")
}

/// Port of `preview_shift`: proposed numbers only, all-or-nothing. Returns
/// `(address id, new number)` in input order; the inputs are never modified.
pub fn preview_shift(
    addresses: &[Address],
    start_measure: f64,
    side: &str,
    rule: &Rule,
    prefix: &str,
    steps: i64,
) -> Result<Vec<(String, String)>, DomainError> {
    let parity = rule.parity(side)?;
    finite(start_measure, "start_measure")?;
    if start_measure < 0.0 || steps == 0 {
        return Err(DomainError::new("invalid shift operation"));
    }
    let prefix = route_prefix(prefix)?;
    let ids: HashSet<&str> = addresses.iter().map(|row| row.id.as_str()).collect();
    if ids.len() != addresses.len() {
        return Err(DomainError::new("duplicate address ID"));
    }
    let style = rule.suffix_style.as_str();
    let mut changed: Vec<(String, String)> = Vec::new();
    for row in addresses {
        if row.side != side || row.measure < start_measure || row.state != "proposed" {
            continue;
        }
        let Some((base, rank)) = parse_number(&row.number, &prefix, style) else {
            return Err(DomainError::new("cannot shift inconsistent raw number"));
        };
        if base % 2 != parity {
            return Err(DomainError::new("cannot shift inconsistent raw number"));
        }
        let new_base = steps
            .checked_mul(2)
            .and_then(|delta| base.checked_add(delta))
            .ok_or_else(|| DomainError::new("invalid shift operation"))?;
        if new_base <= 0 {
            return Err(DomainError::new("shift crosses first house number"));
        }
        changed.push((
            row.id.clone(),
            format_number(new_base, rank, &prefix, style),
        ));
    }
    let effective_number = |row: &Address| -> String {
        changed
            .iter()
            .find(|(id, _)| *id == row.id)
            .map_or_else(|| row.number.clone(), |(_, number)| number.clone())
    };
    let effective: Vec<String> = addresses.iter().map(effective_number).collect();
    if effective.iter().collect::<HashSet<_>>().len() != effective.len() {
        return Err(DomainError::new(
            "shift would duplicate or overwrite occupied number",
        ));
    }
    let order_error = || DomainError::new("shift would violate route anchor order");
    let mut anchors: Vec<&Address> = addresses
        .iter()
        .filter(|row| row.side == side && row.state != "reserved")
        .collect();
    anchors.sort_by(|a, b| {
        a.measure
            .partial_cmp(&b.measure)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut previous: Option<((i64, i64), f64)> = None;
    for row in anchors {
        let value = parse_number(&effective_number(row), &prefix, style)
            .filter(|value| value.0 % 2 == parity)
            .ok_or_else(order_error)?;
        if previous.is_some_and(|(last, measure)| value <= last || row.measure == measure) {
            return Err(order_error());
        }
        previous = Some((value, row.measure));
    }
    Ok(changed)
}

/// Port of `proposal_transition`: legal state change only. The adapter still
/// enforces actor, revision and uniqueness constraints.
pub fn proposal_transition(
    state: &str,
    action: &str,
    reviewer: bool,
    comment: Option<&str>,
    rule: Option<&Rule>,
    eligible: bool,
) -> Result<&'static str, DomainError> {
    match (state, action) {
        ("draft", "submit") => {
            if !eligible {
                return Err(DomainError::new(
                    "ineligible building cannot enter proposal",
                ));
            }
            Ok("submitted")
        }
        ("submitted", "reject") => {
            if !reviewer || comment.is_none_or(|value| value.trim().is_empty()) {
                return Err(DomainError::new("rejection requires reviewer and reason"));
            }
            Ok("draft")
        }
        ("submitted", "approve") => {
            if !reviewer || !eligible || rule.is_none_or(|rule| rule.authority.is_none()) {
                return Err(DomainError::new(
                    "approval requires reviewer, authoritative rule and eligibility",
                ));
            }
            Ok("approved")
        }
        _ => Err(DomainError(format!(
            "invalid proposal transition: {state}/{action}"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurveyResult {
    pub building_id: String,
    pub condition: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressSummary {
    pub positions: usize,
    pub houses: usize,
    pub vacant: usize,
    pub other: usize,
    /// Percentage of `target`; absent without a positive target.
    pub completion: Option<f64>,
}

/// Port of `summarize_progress`: latest accepted result per building; a
/// conflicting accepted snapshot fails instead of being guessed.
pub fn summarize_progress(
    surveys: &[SurveyResult],
    target: Option<i64>,
) -> Result<ProgressSummary, DomainError> {
    if target.is_some_and(|value| value < 0) {
        return Err(DomainError::new(
            "target must be a nonnegative integer or absent",
        ));
    }
    let mut accepted: Vec<(&str, &str)> = Vec::new();
    for row in surveys {
        if row.building_id.is_empty()
            || !matches!(row.condition.as_str(), "house" | "vacant" | "other")
        {
            return Err(DomainError::new("invalid survey result"));
        }
        if !matches!(
            row.state.as_str(),
            "accepted" | "draft" | "submitted" | "rejected"
        ) {
            return Err(DomainError::new("invalid survey state"));
        }
        if row.state != "accepted" {
            continue;
        }
        match accepted.iter().find(|(id, _)| *id == row.building_id) {
            Some((_, condition)) if *condition != row.condition => {
                return Err(DomainError::new(
                    "conflicting accepted snapshots; resolve latest before metrics",
                ));
            }
            Some(_) => {}
            None => accepted.push((row.building_id.as_str(), row.condition.as_str())),
        }
    }
    let count = |condition: &str| accepted.iter().filter(|(_, c)| *c == condition).count();
    Ok(ProgressSummary {
        positions: accepted.len(),
        houses: count("house"),
        vacant: count("vacant"),
        other: count("other"),
        completion: target
            .filter(|value| *value > 0)
            .map(|value| accepted.len() as f64 / value as f64 * 100.0),
    })
}

/// Port of `validate_import_counts`: `read == accepted + rejected`, all nonnegative.
pub fn validate_import_counts(read: i64, accepted: i64, rejected: i64) -> Result<i64, DomainError> {
    if read < 0 || accepted < 0 || rejected < 0 {
        return Err(DomainError::new(
            "import counts must be nonnegative integers",
        ));
    }
    if accepted.checked_add(rejected) != Some(read) {
        return Err(DomainError::new("import counts must reconcile"));
    }
    Ok(read)
}

const SAFE_EXPORT_FIELDS: &[&str] = &[
    "building_id",
    "house_number",
    "old_number",
    "proposed_number",
    "approved_number",
    "route_name",
    "area_name",
    "parcel_number",
    "sheet_number",
    "state",
    "crs",
];

/// Port of `public_export_record`: allowlisted flat scalar fields only (null,
/// string or integer; nested, boolean and float values are dropped).
pub fn public_export_record(
    record: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::Value;
    record
        .iter()
        .filter(|(key, value)| {
            SAFE_EXPORT_FIELDS.contains(&key.as_str())
                && match value {
                    Value::Null | Value::String(_) => true,
                    Value::Number(number) => number.is_i64() || number.is_u64(),
                    _ => false,
                }
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Port of `certificate_issuance`: pure status gate, not authorization.
pub fn certificate_issuance(
    state: &str,
    template_verified: bool,
    rule: &Rule,
) -> Result<&'static str, DomainError> {
    if state != "approved" {
        return Err(DomainError::new("certificate requires approved number"));
    }
    Ok(if template_verified && rule.authority.is_some() {
        "official"
    } else {
        "draft"
    })
}

/// Port of `classify_reconciliation`.
pub fn classify_reconciliation(
    certificate: Option<&str>,
    cad: Option<&str>,
    survey: Option<&str>,
    surveyed: bool,
    exists: bool,
) -> Result<&'static str, DomainError> {
    let certificate = certificate.filter(|value| !value.is_empty());
    let cad_value = cad.filter(|value| !value.is_empty());
    if !surveyed && (survey.is_some() || !exists) {
        return Err(DomainError::new("survey result requires a survey"));
    }
    if surveyed && !exists {
        return Ok("no_longer_exists");
    }
    if surveyed && certificate.is_none() && cad_value.is_none() {
        return Ok("new_building");
    }
    if let (Some(certificate), Some(cad)) = (certificate, cad_value) {
        if certificate != cad {
            return Ok("cad_certificate_mismatch");
        }
    }
    if !surveyed {
        return Ok("not_surveyed");
    }
    // Python `certificate or cad` keeps an empty certificate falsy.
    let reference = certificate.or(cad);
    match survey {
        Some(value) if Some(value) == reference => Ok("matched"),
        _ => Ok("number_mismatch"),
    }
}

#[derive(Debug, Clone)]
pub struct EvidenceCandidate {
    pub building_id: String,
    pub route_id: String,
    pub old_number: Option<String>,
    pub new_number: Option<String>,
}

/// Port of `match_certificate`; returns `(building_id, reason)`.
pub fn match_certificate(
    candidates: &[EvidenceCandidate],
    route_id: &str,
    old_number: Option<&str>,
    new_number: Option<&str>,
) -> Result<(Option<String>, &'static str), DomainError> {
    if route_id.is_empty() {
        return Err(DomainError::new("route required"));
    }
    let rows: Vec<&EvidenceCandidate> = candidates
        .iter()
        .filter(|row| row.route_id == route_id)
        .collect();
    let fields: [(&str, Option<&str>); 2] = [("old", old_number), ("new", new_number)];
    for (field, number) in fields {
        let Some(number) = number.filter(|value| !value.is_empty()) else {
            continue;
        };
        let ids: BTreeSet<&str> = rows
            .iter()
            .filter(|row| {
                let value = if field == "old" {
                    &row.old_number
                } else {
                    &row.new_number
                };
                value.as_deref() == Some(number)
            })
            .map(|row| row.building_id.as_str())
            .collect();
        if ids.len() == 1 {
            let reason = if field == "old" {
                "unique_old_number"
            } else {
                "unique_new_number"
            };
            return Ok((ids.into_iter().next().map(str::to_owned), reason));
        }
        if ids.len() > 1 {
            let reason = if field == "old" {
                "ambiguous_old_number"
            } else {
                "ambiguous_new_number"
            };
            return Ok((None, reason));
        }
    }
    Ok((None, "no_match"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> Rule {
        Rule::new("v1", true, "letters", 50.0, Some("QD")).unwrap()
    }

    #[test]
    fn parses_and_formats_like_python() {
        assert_eq!(parse_number("12/3A/5B", "12/3A/", "letters"), Some((5, 2)));
        assert_eq!(parse_number("7-2", "", "dash"), Some((7, 2)));
        assert_eq!(parse_number("7-2", "", "letters"), None);
        assert_eq!(parse_number("07", "", "letters"), None);
        assert_eq!(format_number(9, 27, "", "letters"), "9AA");
        assert_eq!(letters_rank("AA"), 27);
    }

    #[test]
    fn suggests_empty_side_gap_and_subnumber() {
        let r = rule();
        let empty = suggest_number(&[], 10.0, "right", &r, SuggestOptions::default()).unwrap();
        assert_eq!(
            (empty.number.as_deref(), empty.reason),
            (Some("2"), "empty_route_side")
        );
        let rows = vec![
            Address::new("a", "1", 5.0, "left", "approved").unwrap(),
            Address::new("b", "3", 15.0, "left", "approved").unwrap(),
        ];
        let sub = suggest_number(&rows, 10.0, "left", &r, SuggestOptions::default()).unwrap();
        assert_eq!(
            (sub.number.as_deref(), sub.reason),
            (Some("1A"), "subnumber")
        );
    }

    #[test]
    fn locates_side_and_measure() {
        let loc = locate_on_route((20.0, -10.0), &[(0.0, 0.0), (100.0, 0.0)], "EPSG:3857").unwrap();
        assert_eq!(loc.side, Some("right"));
        assert!((loc.measure - 20.0).abs() < 1e-9 && (loc.distance - 10.0).abs() < 1e-9);
    }

    fn suggested(rows: &[Address], measure: f64, side: &str, rule: &Rule) -> Option<String> {
        suggest_number(rows, measure, side, rule, SuggestOptions::default())
            .unwrap()
            .number
    }

    // Mirrors `NumberingTests` in tests/modules/test_house_numbering_domain.py.
    #[test]
    fn numbering_cases_match_python_oracle() {
        let r = rule();
        let row = |id: &str, number: &str, measure: f64, state: &str| {
            Address::new(id, number, measure, "right", state).unwrap()
        };
        let (a, b, c) = (
            row("a", "100", 10.0, "approved"),
            row("b", "102", 30.0, "approved"),
            row("c", "106", 30.0, "approved"),
        );
        let even = Rule::new("v1", true, "letters", 150.0, None).unwrap();
        // gap before suffix, suffixes and existing number
        assert_eq!(
            suggested(&[a.clone(), c.clone()], 20.0, "right", &even).as_deref(),
            Some("102")
        );
        assert_eq!(
            suggested(&[a.clone(), b.clone()], 20.0, "right", &even).as_deref(),
            Some("100A")
        );
        let taken = [a.clone(), b.clone(), row("x", "100A", 15.0, "proposed")];
        assert_eq!(
            suggested(&taken, 20.0, "right", &even).as_deref(),
            Some("100B")
        );
        let existing = SuggestOptions {
            existing_id: Some("a"),
            ..SuggestOptions::default()
        };
        assert_eq!(
            suggest_number(&[a.clone(), b.clone()], 20.0, "right", &even, existing)
                .unwrap()
                .number
                .as_deref(),
            Some("100")
        );
        let dash = Rule::new("v2", true, "dash", 150.0, None).unwrap();
        assert_eq!(
            suggested(&[a.clone(), b.clone()], 20.0, "right", &dash).as_deref(),
            Some("100-1")
        );
        // alley prefix
        let alley = [
            row("x", "155/3/2", 10.0, "approved"),
            row("y", "155/3/4", 30.0, "approved"),
        ];
        let options = SuggestOptions {
            prefix: "155/3",
            ..SuggestOptions::default()
        };
        assert_eq!(
            suggest_number(&alley, 20.0, "right", &even, options)
                .unwrap()
                .number
                .as_deref(),
            Some("155/3/2A")
        );
        // parity, direction and bounds
        assert_eq!(suggested(&[], 20.0, "left", &r).as_deref(), Some("1"));
        assert_eq!(suggested(&[], 20.0, "right", &r).as_deref(), Some("2"));
        assert_eq!(
            suggested(&[a.clone()], 40.0, "right", &r).as_deref(),
            Some("102")
        );
        assert_eq!(
            suggested(&[a.clone()], 0.0, "right", &r).as_deref(),
            Some("98")
        );
        assert_eq!(
            suggested(&[row("first", "2", 10.0, "approved")], 0.0, "right", &r),
            None
        );
        let far = SuggestOptions {
            distance: 151.0,
            ..SuggestOptions::default()
        };
        assert_eq!(
            suggest_number(&[], 20.0, "right", &r, far).unwrap().number,
            None
        );
        let even_left = Rule::new("v3", false, "letters", 150.0, None).unwrap();
        assert_eq!(
            suggested(&[], 20.0, "left", &even_left).as_deref(),
            Some("2")
        );
        // reserved slots occupy numbers but are not anchors; other side ignored
        let mixed = [
            a.clone(),
            c.clone(),
            row("r", "102", 25.0, "reserved"),
            Address::new("l", "103", 18.0, "left", "approved").unwrap(),
        ];
        assert_eq!(
            suggested(&mixed, 20.0, "right", &even).as_deref(),
            Some("104")
        );
        // ambiguous, inconsistent and nonmonotonic anchors never guess
        assert_eq!(
            suggested(
                &[a.clone(), row("tie", "104", 10.0, "approved")],
                20.0,
                "right",
                &even
            ),
            None
        );
        assert_eq!(
            suggested(
                &[row("raw", "C5/2", 10.0, "approved")],
                20.0,
                "right",
                &even
            ),
            None
        );
        assert_eq!(
            suggested(
                &[
                    row("x", "106", 10.0, "approved"),
                    row("y", "100", 30.0, "approved")
                ],
                20.0,
                "right",
                &even
            ),
            None
        );
        assert!(suggest_number(&[], 20.0, "middle", &even, SuggestOptions::default()).is_err());
        assert!(suggest_number(&[], f64::NAN, "right", &even, SuggestOptions::default()).is_err());
    }

    // Mirrors `AdditionalDomainTests` oriented-measure and certificate cases.
    #[test]
    fn locates_orientation_and_matches_certificates_uniquely() {
        let metre = "verified-meter";
        let a = locate_on_route((5.0, 3.0), &[(0.0, 0.0), (10.0, 0.0)], metre).unwrap();
        assert_eq!((a.measure, a.distance, a.side), (5.0, 3.0, Some("left")));
        let b = locate_on_route((5.0, 3.0), &[(10.0, 0.0), (0.0, 0.0)], metre).unwrap();
        assert_eq!(b.side, Some("right"));
        let on_line = locate_on_route((5.0, 0.0), &[(0.0, 0.0), (10.0, 0.0)], metre).unwrap();
        assert_eq!(on_line.side, None);
        let corner =
            locate_on_route((2.0, 2.0), &[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)], metre).unwrap();
        assert_eq!(corner.side, None);
        assert!(locate_on_route((5.0, 0.0), &[(0.0, 0.0), (10.0, 0.0)], "").is_err());
        assert!(locate_on_route((5.0, 0.0), &[(0.0, 0.0), (0.0, 0.0)], metre).is_err());

        let cand = |id: &str, route: &str, old: &str, new: &str| EvidenceCandidate {
            building_id: id.to_owned(),
            route_id: route.to_owned(),
            old_number: Some(old.to_owned()),
            new_number: Some(new.to_owned()),
        };
        let mut candidates = vec![
            cand("a", "r", "old1", "100"),
            cand("b", "r", "old2", "102"),
            cand("foreign", "other", "old1", "100"),
        ];
        let matched = |rows: &[EvidenceCandidate], old: Option<&str>, new: Option<&str>| {
            match_certificate(rows, "r", old, new).unwrap().0
        };
        assert_eq!(
            matched(&candidates, Some("old1"), Some("102")).as_deref(),
            Some("a")
        );
        assert_eq!(
            matched(&candidates, None, Some("102")).as_deref(),
            Some("b")
        );
        assert_eq!(matched(&candidates, Some("none"), Some("999")), None);
        candidates.push(cand("c", "r", "old1", "104"));
        assert_eq!(matched(&candidates, Some("old1"), Some("100")), None);
    }

    fn addr(id: &str, number: &str, measure: f64, state: &str) -> Address {
        Address::new(id, number, measure, "right", state).unwrap()
    }

    #[test]
    fn shift_protects_locked_and_is_pure() {
        // `left_odd` rule: the right side carries even numbers.
        let r = Rule::new("v1", true, "letters", 150.0, None).unwrap();
        let rows = vec![
            addr("x", "100", 10.0, "proposed"),
            addr("y", "102", 20.0, "proposed"),
            addr("z", "106", 50.0, "approved"),
        ];
        assert_eq!(
            preview_shift(&rows, 15.0, "right", &r, "", 1).unwrap(),
            vec![("y".to_owned(), "104".to_owned())]
        );
        assert_eq!(rows[1].number, "102");
        let blocked = vec![
            rows[0].clone(),
            rows[1].clone(),
            addr("z", "104", 50.0, "approved"),
        ];
        assert!(preview_shift(&blocked, 15.0, "right", &r, "", 1).is_err());
        assert!(preview_shift(&rows, 15.0, "right", &r, "", 0).is_err());
        assert!(preview_shift(&rows, -1.0, "right", &r, "", 1).is_err());
        // The first proposed number may not shift to zero or below.
        let low = vec![addr("a", "2", 10.0, "proposed")];
        assert!(preview_shift(&low, 0.0, "right", &r, "", -1).is_err());
        assert!(preview_shift(&low, 0.0, "right", &r, "", i64::MAX).is_err());
    }

    #[test]
    fn proposal_transitions_require_reviewer_authority_and_reason() {
        let official = Rule::new("official", true, "letters", 150.0, Some("ref")).unwrap();
        let draft = Rule::new("draft", true, "letters", 150.0, None).unwrap();
        assert_eq!(
            proposal_transition("draft", "submit", false, None, None, true).unwrap(),
            "submitted"
        );
        assert_eq!(
            proposal_transition("submitted", "reject", true, Some("fix"), None, true).unwrap(),
            "draft"
        );
        assert_eq!(
            proposal_transition("submitted", "approve", true, None, Some(&official), true).unwrap(),
            "approved"
        );
        for (state, action, reviewer, comment, rule, eligible) in [
            ("submitted", "approve", true, None, Some(&draft), true),
            ("submitted", "approve", false, None, Some(&official), true),
            ("submitted", "approve", true, None, Some(&official), false),
            ("submitted", "approve", true, None, None, true),
            ("approved", "submit", false, None, None, true),
            ("submitted", "reject", true, None, None, true),
            ("submitted", "reject", true, Some("  "), None, true),
            ("draft", "submit", false, None, None, false),
        ] {
            assert!(
                proposal_transition(state, action, reviewer, comment, rule, eligible).is_err(),
                "{state}/{action} must be rejected"
            );
        }
    }

    #[test]
    fn unlinked_reconciliation_needs_certificate() {
        assert_eq!(
            classify_unlinked_reconciliation(Some("100")).unwrap(),
            "certificate_unmatched"
        );
        assert!(classify_unlinked_reconciliation(None).is_err());
        assert!(classify_unlinked_reconciliation(Some("")).is_err());
    }

    fn survey(id: &str, condition: &str, state: &str) -> SurveyResult {
        SurveyResult {
            building_id: id.to_owned(),
            condition: condition.to_owned(),
            state: state.to_owned(),
        }
    }

    #[test]
    fn progress_and_import_accounting() {
        let mut surveys = vec![
            survey("a", "house", "accepted"),
            survey("b", "vacant", "accepted"),
            survey("c", "house", "draft"),
            survey("a", "house", "accepted"),
        ];
        assert_eq!(
            summarize_progress(&surveys, Some(4)).unwrap(),
            ProgressSummary {
                positions: 2,
                houses: 1,
                vacant: 1,
                other: 0,
                completion: Some(50.0)
            }
        );
        assert_eq!(summarize_progress(&surveys, None).unwrap().completion, None);
        assert_eq!(
            summarize_progress(&surveys, Some(0)).unwrap().completion,
            None
        );
        assert!(summarize_progress(&surveys, Some(-1)).is_err());
        assert!(summarize_progress(&[survey("", "house", "accepted")], None).is_err());
        assert!(summarize_progress(&[survey("a", "removed", "accepted")], None).is_err());
        assert!(summarize_progress(&[survey("a", "house", "closed")], None).is_err());
        surveys.push(survey("a", "vacant", "accepted"));
        assert!(summarize_progress(&surveys, Some(4)).is_err());
        assert_eq!(validate_import_counts(10, 7, 3).unwrap(), 10);
        assert!(validate_import_counts(10, 7, 2).is_err());
        assert!(validate_import_counts(-1, 0, -1).is_err());
        assert!(validate_import_counts(1, i64::MAX, 1).is_err());
    }

    #[test]
    fn safe_exports_and_certificate_gate() {
        let record = serde_json::json!({
            "house_number": "100",
            "route_name": "Đường A",
            "parcel_number": null,
            "state": 3,
            "crs": 1.5,
            "sheet_number": true,
            "name": "secret",
            "cccd": "secret",
            "phone": "secret",
            "nested": {"name": "secret"}
        });
        let safe = public_export_record(record.as_object().unwrap());
        let mut keys: Vec<&str> = safe.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["house_number", "parcel_number", "route_name", "state"]
        );
        let nested = serde_json::json!({"house_number": {"cccd": "secret"}});
        assert!(public_export_record(nested.as_object().unwrap()).is_empty());
        let official = Rule::new("v", true, "letters", 150.0, Some("ref")).unwrap();
        assert_eq!(
            certificate_issuance("approved", true, &official).unwrap(),
            "official"
        );
        assert_eq!(
            certificate_issuance("approved", false, &official).unwrap(),
            "draft"
        );
        let draft = Rule::new("v", true, "letters", 150.0, None).unwrap();
        assert_eq!(
            certificate_issuance("approved", true, &draft).unwrap(),
            "draft"
        );
        assert!(certificate_issuance("proposed", true, &official).is_err());
    }

    #[test]
    fn classifies_reconciliation() {
        assert_eq!(
            classify_reconciliation(Some("2"), None, Some("2"), true, true).unwrap(),
            "matched"
        );
        assert_eq!(
            classify_reconciliation(None, None, None, false, true).unwrap(),
            "not_surveyed"
        );
        assert_eq!(
            classify_reconciliation(Some("1"), Some("2"), None, false, true).unwrap(),
            "cad_certificate_mismatch"
        );
    }
}
