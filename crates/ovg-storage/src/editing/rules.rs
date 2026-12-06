//! SPEC 092 project data rules: coded/range domains, subtypes, constraint and
//! calculation attribute rules and saved topology rules. One versioned document
//! per project (`editing.project_rules`), validated on save and enforced inside
//! `commit_inner`, so every client and entry point gets the same checks.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use ovg_core::expr::{self, Ast};
use ovg_core::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::domain::{canonical_attribute, py_eq, EditError, FieldDef};
use super::{db_error, get, gis_denied, EditScope, OpType, Permission, Prepared};

const MAX_DOCUMENT_BYTES: usize = 1_048_576;
const MAX_DOMAINS: usize = 200;
const MAX_CODES: usize = 500;
const MAX_SOURCES: usize = 200;
const MAX_ATTRIBUTE_RULES: usize = 50;
const MAX_TOPOLOGY_RULES: usize = 20;
const MAX_SUBTYPES: usize = 100;
/// Violations returned by one rejected commit.
pub const MAX_COMMIT_VIOLATIONS: usize = 50;
/// Features scanned and violations listed by the read-only audit.
pub const AUDIT_MAX_FEATURES: i64 = 50_000;
const AUDIT_MAX_ITEMS: usize = 500;
pub const TOPOLOGY_KINDS: [&str; 4] = [
    "must_not_overlap",
    "must_not_have_gaps",
    "must_be_covered_by",
    "endpoints_must_be_snapped",
];
/// Whether `$3` can serve as the topology reference of layer `$4`: an active Polygon layer of
/// the project with the same storage CRS. Checked on save and again whenever a rule runs.
pub(super) const REFERENCE_SQL: &str = "SELECT EXISTS (SELECT 1 FROM spatial.data_sources r
      WHERE r.organization_id=$1 AND r.project_id=$2 AND r.id=$3
        AND r.lifecycle='active' AND r.geometry_family='Polygon'
        AND r.stored_crs=(SELECT s.stored_crs FROM spatial.data_sources s
          WHERE s.organization_id=$1 AND s.project_id=$2 AND s.id=$4))";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RulesDocument {
    #[serde(default)]
    pub domains: Vec<Domain>,
    #[serde(default)]
    pub sources: BTreeMap<Uuid, SourceRules>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    pub id: String,
    pub name: String,
    pub field_type: String,
    /// `coded` or `range`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codes: Vec<Code>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    pub code: Value,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRules {
    /// field_id -> domain id
    #[serde(default)]
    pub field_domains: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtype: Option<Subtype>,
    #[serde(default)]
    pub attribute_rules: Vec<AttributeRule>,
    #[serde(default)]
    pub topology_rules: Vec<TopologyRule>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subtype {
    pub field: String,
    pub values: Vec<SubtypeValue>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SubtypeValue {
    pub code: Value,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub defaults: Map<String, Value>,
    /// field_id -> domain id, overriding `field_domains` for this subtype.
    #[serde(default)]
    pub domains: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AttributeRule {
    pub id: String,
    pub name: String,
    /// `constraint` (must be true) or `calculation` (stored into `field`).
    pub kind: String,
    pub expression: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyRule {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_source_id: Option<Uuid>,
    #[serde(default)]
    pub at_commit: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesUpdate {
    pub base_revision: i32,
    pub document: RulesDocument,
}

enum DomainKind {
    Coded(Vec<Value>),
    Range(Option<Value>, Option<Value>),
}

struct CompiledDomain {
    id: String,
    name: String,
    field_type: String,
    kind: DomainKind,
}

/// (code, defaults, field -> domain index)
type SubtypeEntry = (Value, Map<String, Value>, BTreeMap<String, usize>);

struct CompiledSubtype {
    field: FieldDef,
    values: Vec<SubtypeEntry>,
}

enum RuleKind {
    Constraint,
    Calculation(String),
}

struct CompiledRule {
    id: String,
    name: String,
    message: Option<String>,
    kind: RuleKind,
    ast: Ast,
}

/// One source's rules, resolved against its current fields.
pub(super) struct Compiled {
    domains: Vec<CompiledDomain>,
    field_domains: BTreeMap<String, usize>,
    subtype: Option<CompiledSubtype>,
    rules: Vec<CompiledRule>,
    pub(super) topology: Vec<TopologyRule>,
}

#[derive(Debug, Serialize)]
pub struct Violation {
    pub feature_id: String,
    pub rule: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    pub message: String,
}

fn identifier(value: &str) -> bool {
    let b = value.as_bytes();
    (1..=64).contains(&b.len())
        && b[0].is_ascii_alphabetic()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn label(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.contains('\0')
}

fn display(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn typed(field_type: &str) -> FieldDef {
    FieldDef {
        field_id: String::new(),
        field_type: field_type.to_owned(),
        nullable: false,
        schema_revision: String::new(),
    }
}

/// Exact order of two canonical decimals (`-?digits[.digits]`, no padding zeros).
fn cmp_decimal(a: &str, b: &str) -> Ordering {
    let split = |s: &str| {
        let negative = s.starts_with('-');
        let body = s.trim_start_matches('-');
        let (whole, frac) = body.split_once('.').unwrap_or((body, ""));
        (negative && body != "0", whole.to_owned(), frac.to_owned())
    };
    let magnitude = |(_, i, f): &(bool, String, String), (_, j, g): &(bool, String, String)| {
        let width = f.len().max(g.len());
        i.len()
            .cmp(&j.len())
            .then_with(|| i.cmp(j))
            .then_with(|| format!("{f:0<width$}").cmp(&format!("{g:0<width$}")))
    };
    let (x, y) = (split(a), split(b));
    match (x.0, y.0) {
        (false, false) => magnitude(&x, &y),
        (true, true) => magnitude(&y, &x),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
    }
}

fn compare(field_type: &str, a: &Value, b: &Value) -> Option<Ordering> {
    match field_type {
        "integer" => Some(a.as_i64()?.cmp(&b.as_i64()?)),
        "decimal" => Some(cmp_decimal(a.as_str()?, b.as_str()?)),
        "timestamp" => {
            Some(expr::timestamp_millis(a.as_str()?)?.cmp(&expr::timestamp_millis(b.as_str()?)?))
        }
        _ => None,
    }
}

impl CompiledDomain {
    fn violation(&self, value: &Value) -> Option<String> {
        if value.is_null() {
            return None;
        }
        match &self.kind {
            DomainKind::Coded(codes) => (!codes.contains(value)).then(|| {
                format!(
                    "giá trị '{}' không thuộc miền '{}'",
                    display(value),
                    self.name
                )
            }),
            DomainKind::Range(min, max) => {
                let outside = |bound: &Option<Value>, side: Ordering| {
                    bound.as_ref().is_some_and(|b| {
                        compare(&self.field_type, value, b).is_none_or(|o| o == side)
                    })
                };
                (outside(min, Ordering::Less) || outside(max, Ordering::Greater)).then(|| {
                    let show = |b: &Option<Value>| b.as_ref().map_or("…".to_owned(), display);
                    format!(
                        "giá trị {} nằm ngoài khoảng {} – {} của miền '{}'",
                        display(value),
                        show(min),
                        show(max),
                        self.name
                    )
                })
            }
        }
    }
}

fn compile_domain(domain: &Domain) -> Result<CompiledDomain, String> {
    let id = &domain.id;
    if !identifier(id) {
        return Err(format!(
            "mã miền '{id}' không hợp lệ (chữ, số, _; tối đa 64)"
        ));
    }
    if domain.name.trim().is_empty() || !label(&domain.name, 120) {
        return Err(format!("miền '{id}' cần tên 1–120 ký tự"));
    }
    let canonical = |value: &Value| {
        canonical_attribute(&typed(&domain.field_type), value)
            .map_err(|reason| format!("miền '{id}': giá trị {value} không hợp lệ ({reason})"))
    };
    let kind = match (domain.kind.as_str(), domain.field_type.as_str()) {
        ("coded", "text" | "integer" | "decimal") => {
            if domain.codes.is_empty() || domain.codes.len() > MAX_CODES {
                return Err(format!("miền '{id}' cần 1–{MAX_CODES} mã"));
            }
            if domain.min.is_some() || domain.max.is_some() {
                return Err(format!("miền mã '{id}' không dùng min/max"));
            }
            let mut codes = Vec::with_capacity(domain.codes.len());
            for code in &domain.codes {
                let value = canonical(&code.code)?;
                if codes.contains(&value) {
                    return Err(format!("miền '{id}' có mã trùng {}", display(&value)));
                }
                if !label(&code.label, 200) {
                    return Err(format!("miền '{id}': nhãn tối đa 200 ký tự"));
                }
                codes.push(value);
            }
            DomainKind::Coded(codes)
        }
        ("range", "integer" | "decimal" | "timestamp") => {
            if !domain.codes.is_empty() || (domain.min.is_none() && domain.max.is_none()) {
                return Err(format!("miền khoảng '{id}' cần min hoặc max, không có mã"));
            }
            let min = domain.min.as_ref().map(canonical).transpose()?;
            let max = domain.max.as_ref().map(canonical).transpose()?;
            if let (Some(lo), Some(hi)) = (&min, &max) {
                if compare(&domain.field_type, lo, hi) == Some(Ordering::Greater) {
                    return Err(format!("miền '{id}': min lớn hơn max"));
                }
            }
            DomainKind::Range(min, max)
        }
        _ => {
            return Err(format!(
                "miền '{id}': kiểu {} không hỗ trợ dạng {}",
                domain.field_type, domain.kind
            ))
        }
    };
    Ok(CompiledDomain {
        id: id.clone(),
        name: domain.name.trim().to_owned(),
        field_type: domain.field_type.clone(),
        kind,
    })
}

fn compile_domains(document: &RulesDocument) -> Result<Vec<CompiledDomain>, String> {
    if document.domains.len() > MAX_DOMAINS || document.sources.len() > MAX_SOURCES {
        return Err(format!(
            "tối đa {MAX_DOMAINS} miền và {MAX_SOURCES} lớp có quy tắc"
        ));
    }
    let mut out: Vec<CompiledDomain> = Vec::with_capacity(document.domains.len());
    for domain in &document.domains {
        let compiled = compile_domain(domain)?;
        if out.iter().any(|d| d.id == compiled.id) {
            return Err(format!("mã miền '{}' bị trùng", compiled.id));
        }
        out.push(compiled);
    }
    Ok(out)
}

fn compile_source(
    domains: Vec<CompiledDomain>,
    rules: &SourceRules,
    fields: &[FieldDef],
) -> Result<Compiled, String> {
    let field = |id: &str| {
        fields
            .iter()
            .find(|f| f.field_id == id)
            .ok_or_else(|| format!("trường '{id}' không có trong schema hiện tại"))
    };
    let assign = |field_id: &str, domain_id: &str| -> Result<usize, String> {
        let f = field(field_id)?;
        let index = domains
            .iter()
            .position(|d| d.id == domain_id)
            .ok_or_else(|| format!("miền '{domain_id}' không tồn tại"))?;
        if domains[index].field_type != f.field_type {
            return Err(format!(
                "miền '{domain_id}' ({}) không khớp kiểu trường '{field_id}' ({})",
                domains[index].field_type, f.field_type
            ));
        }
        Ok(index)
    };
    let mut field_domains = BTreeMap::new();
    for (field_id, domain_id) in &rules.field_domains {
        field_domains.insert(field_id.clone(), assign(field_id, domain_id)?);
    }
    let subtype = match &rules.subtype {
        None => None,
        Some(sub) => {
            let def = field(&sub.field)?;
            if !matches!(def.field_type.as_str(), "text" | "integer") {
                return Err("trường phân loại (subtype) phải là text hoặc integer".to_owned());
            }
            if sub.values.is_empty() || sub.values.len() > MAX_SUBTYPES {
                return Err(format!("phân loại cần 1–{MAX_SUBTYPES} giá trị"));
            }
            let mut values: Vec<SubtypeEntry> = Vec::new();
            for item in &sub.values {
                let code = canonical_attribute(&typed(&def.field_type), &item.code)
                    .map_err(|r| format!("mã phân loại {} không hợp lệ ({r})", item.code))?;
                if values.iter().any(|v| v.0 == code) || !label(&item.label, 200) {
                    return Err(format!(
                        "mã phân loại {} bị trùng hoặc nhãn quá dài",
                        display(&code)
                    ));
                }
                let mut overrides = BTreeMap::new();
                for (field_id, domain_id) in &item.domains {
                    overrides.insert(field_id.clone(), assign(field_id, domain_id)?);
                }
                let mut defaults = Map::new();
                for (field_id, raw) in &item.defaults {
                    let f = field(field_id)?;
                    if field_id == &def.field_id {
                        return Err("không đặt mặc định cho chính trường phân loại".to_owned());
                    }
                    let value = canonical_attribute(&typed(&f.field_type), raw)
                        .map_err(|r| format!("mặc định của '{field_id}' không hợp lệ ({r})"))?;
                    let domain = overrides
                        .get(field_id)
                        .or_else(|| field_domains.get(field_id));
                    if let Some(reason) = domain.and_then(|&i| domains[i].violation(&value)) {
                        return Err(format!("mặc định của '{field_id}': {reason}"));
                    }
                    defaults.insert(field_id.clone(), value);
                }
                values.push((code, defaults, overrides));
            }
            Some(CompiledSubtype {
                field: FieldDef {
                    field_id: def.field_id.clone(),
                    field_type: def.field_type.clone(),
                    nullable: def.nullable,
                    schema_revision: def.schema_revision.clone(),
                },
                values,
            })
        }
    };
    if rules.attribute_rules.len() > MAX_ATTRIBUTE_RULES
        || rules.topology_rules.len() > MAX_TOPOLOGY_RULES
    {
        return Err(format!(
            "tối đa {MAX_ATTRIBUTE_RULES} quy tắc thuộc tính và {MAX_TOPOLOGY_RULES} quy tắc topology mỗi lớp"
        ));
    }
    let names: Vec<String> = fields.iter().map(|f| f.field_id.clone()).collect();
    let mut ids = BTreeSet::new();
    let mut compiled_rules = Vec::with_capacity(rules.attribute_rules.len());
    for rule in &rules.attribute_rules {
        if !identifier(&rule.id) || !ids.insert(rule.id.clone()) {
            return Err(format!("mã quy tắc '{}' không hợp lệ hoặc trùng", rule.id));
        }
        if rule.name.trim().is_empty()
            || !label(&rule.name, 120)
            || rule.message.as_deref().is_some_and(|m| !label(m, 300))
        {
            return Err(format!(
                "quy tắc '{}' cần tên 1–120 ký tự, thông báo tối đa 300",
                rule.id
            ));
        }
        let ast = expr::parse(&rule.expression, Some(&names))
            .map_err(|e| format!("quy tắc '{}': {e}", rule.id))?;
        let kind = match (rule.kind.as_str(), &rule.field) {
            ("constraint", None) => RuleKind::Constraint,
            ("calculation", Some(target)) => RuleKind::Calculation(field(target)?.field_id.clone()),
            _ => {
                return Err(format!(
                    "quy tắc '{}': constraint không có field, calculation cần field",
                    rule.id
                ))
            }
        };
        compiled_rules.push(CompiledRule {
            id: rule.id.clone(),
            name: rule.name.trim().to_owned(),
            message: rule.message.clone().filter(|m| !m.trim().is_empty()),
            kind,
            ast,
        });
    }
    let mut topology_ids = BTreeSet::new();
    for rule in &rules.topology_rules {
        if !identifier(&rule.id) || !topology_ids.insert(rule.id.clone()) {
            return Err(format!(
                "mã quy tắc topology '{}' không hợp lệ hoặc trùng",
                rule.id
            ));
        }
        let needs_reference = matches!(
            rule.kind.as_str(),
            "must_not_have_gaps" | "must_be_covered_by"
        );
        if !TOPOLOGY_KINDS.contains(&rule.kind.as_str())
            || needs_reference != rule.reference_source_id.is_some()
        {
            return Err(format!(
                "quy tắc topology '{}': loại không hỗ trợ hoặc thiếu/thừa lớp tham chiếu",
                rule.id
            ));
        }
        if rule.at_commit && rule.kind == "must_not_have_gaps" {
            // A gap is a property of the whole layer, not of the features one changeset touches.
            return Err(format!(
                "quy tắc topology '{}': kiểm tra khe hở chỉ chạy theo yêu cầu, không khi lưu",
                rule.id
            ));
        }
    }
    Ok(Compiled {
        domains,
        field_domains,
        subtype,
        rules: compiled_rules,
        topology: rules.topology_rules.clone(),
    })
}

/// Rules read decimal fields as numbers; other values keep their JSON form.
pub(super) fn evaluation_attributes(
    attrs: &Map<String, Value>,
    fields: &[FieldDef],
) -> Map<String, Value> {
    let mut out = attrs.clone();
    for field in fields.iter().filter(|f| f.field_type == "decimal") {
        if let Some(Value::String(s)) = attrs.get(&field.field_id) {
            let number = s.parse::<f64>().ok().and_then(serde_json::Number::from_f64);
            out.insert(
                field.field_id.clone(),
                number.map_or(Value::Null, Value::Number),
            );
        }
    }
    out
}

/// Expression result stored into a typed field.
pub(super) fn stored(value: expr::Value, field: &FieldDef) -> Result<Value, String> {
    let json = match (&value, field.field_type.as_str()) {
        (expr::Value::Null, _) => Value::Null,
        (expr::Value::Num(n), "integer") if n.fract() == 0.0 => json!(*n as i64),
        (expr::Value::Num(_), "decimal") | (expr::Value::Bool(_), "boolean") => value.to_json(),
        (expr::Value::Text(_), "text" | "timestamp" | "decimal") => value.to_json(),
        _ => {
            return Err(format!(
                "kết quả {:?} không khớp kiểu trường {}",
                value, field.field_type
            ))
        }
    };
    canonical_attribute(field, &json).map_err(str::to_owned)
}

impl Compiled {
    pub(super) fn uses_geometry(&self) -> bool {
        self.rules.iter().any(|r| r.ast.uses_geometry())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.field_domains.is_empty() && self.subtype.is_none() && self.rules.is_empty()
    }

    /// Name of the calculation rule that stores into `field`, if any.
    pub(super) fn calculated_by(&self, field: &str) -> Option<&str> {
        self.rules
            .iter()
            .find(|r| matches!(&r.kind, RuleKind::Calculation(target) if target == field))
            .map(|r| r.name.as_str())
    }

    /// Subtype defaults for a create: fills fields that are absent or null.
    pub(super) fn with_defaults(
        &self,
        props: Option<&Map<String, Value>>,
    ) -> Option<Map<String, Value>> {
        let sub = self.subtype.as_ref()?;
        let props = props?;
        let code = canonical_attribute(&sub.field, props.get(&sub.field.field_id)?).ok()?;
        let (_, defaults, _) = sub.values.iter().find(|v| v.0 == code)?;
        let mut out = props.clone();
        for (field, value) in defaults {
            if out.get(field).is_none_or(Value::is_null) {
                out.insert(field.clone(), value.clone());
            }
        }
        Some(out)
    }

    /// Calculation rules, then subtype, domain and constraint checks on one feature.
    fn check(
        &self,
        feature_id: &str,
        attrs: &mut Map<String, Value>,
        fields: &[FieldDef],
        metrics: Option<&BTreeMap<String, f64>>,
        now: &str,
        out: &mut Vec<Violation>,
    ) {
        let mut push = |rule: String, field: Option<&str>, message: String| {
            out.push(Violation {
                feature_id: feature_id.to_owned(),
                rule,
                field: field.map(str::to_owned),
                message,
            });
        };
        let evaluate = |ast: &Ast, attrs: &Map<String, Value>| {
            let values = evaluation_attributes(attrs, fields);
            expr::evaluate(
                ast,
                &expr::Context {
                    attrs: &values,
                    geometry: metrics,
                    now: Some(now),
                },
            )
        };
        for rule in &self.rules {
            let RuleKind::Calculation(target) = &rule.kind else {
                continue;
            };
            let Some(field) = fields.iter().find(|f| &f.field_id == target) else {
                continue;
            };
            match evaluate(&rule.ast, &*attrs)
                .map_err(|e| e.0)
                .and_then(|v| stored(v, field))
            {
                Ok(value) => {
                    attrs.insert(target.clone(), value);
                }
                Err(reason) => push(
                    rule.id.clone(),
                    Some(target.as_str()),
                    format!("{}: {reason}", rule.name),
                ),
            }
        }
        let mut overrides = None;
        if let Some(sub) = &self.subtype {
            let value = attrs.get(&sub.field.field_id).unwrap_or(&Value::Null);
            if !value.is_null() {
                match sub.values.iter().find(|v| v.0 == *value) {
                    Some(entry) => overrides = Some(&entry.2),
                    None => push(
                        "subtype".to_owned(),
                        Some(sub.field.field_id.as_str()),
                        format!("'{}' không phải mã phân loại hợp lệ", display(value)),
                    ),
                }
            }
        }
        for field in fields {
            let domain = overrides
                .and_then(|o| o.get(&field.field_id))
                .or_else(|| self.field_domains.get(&field.field_id));
            let Some(domain) = domain.map(|&i| &self.domains[i]) else {
                continue;
            };
            if let Some(reason) =
                domain.violation(attrs.get(&field.field_id).unwrap_or(&Value::Null))
            {
                push(
                    format!("domain:{}", domain.id),
                    Some(field.field_id.as_str()),
                    reason,
                );
            }
        }
        for rule in &self.rules {
            if !matches!(rule.kind, RuleKind::Constraint) {
                continue;
            }
            let failure = match evaluate(&rule.ast, &*attrs) {
                Ok(expr::Value::Bool(true)) => continue,
                Ok(_) => rule
                    .message
                    .clone()
                    .unwrap_or_else(|| format!("không thỏa điều kiện '{}'", rule.name)),
                Err(e) => format!("{}: {e}", rule.name),
            };
            push(rule.id.clone(), None, failure);
        }
    }
}

pub(super) fn violation_error(violations: Vec<Violation>) -> EditError {
    let summary: Vec<String> = violations
        .iter()
        .take(3)
        .map(|v| match &v.field {
            Some(field) => format!("{} · {field}: {}", v.feature_id, v.message),
            None => format!("{}: {}", v.feature_id, v.message),
        })
        .collect();
    let more = violations.len().saturating_sub(3);
    let message = format!(
        "Vi phạm quy tắc dữ liệu, changeset chưa được lưu: {}{}",
        summary.join("; "),
        if more > 0 {
            format!(" (+{more})")
        } else {
            String::new()
        }
    );
    EditError::validation("DATA_RULE_VIOLATION", message)
        .with_details(json!({"violations": violations, "draft_preserved": true}))
}

/// PostGIS metrics for the shared `$` variables; `{g}` is the geometry expression.
/// Planar values are in the layer CRS; EPSG:4326 layers use the ellipsoid for them too.
pub(super) const METRICS_SQL: &str = "ST_SRID({g}) AS srid,
    CASE WHEN ST_SRID({g})=4326 THEN ST_Area(e.geog) ELSE ST_Area({g}) END AS area,
    CASE WHEN ST_SRID({g})=4326 THEN ST_Length(e.geog) ELSE ST_Length({g}) END AS length,
    CASE WHEN ST_SRID({g})=4326 THEN ST_Perimeter(e.geog) ELSE ST_Perimeter({g}) END AS perimeter,
    CASE WHEN GeometryType({g})='POINT' THEN ST_X({g}) END AS x,
    CASE WHEN GeometryType({g})='POINT' THEN ST_Y({g}) END AS y,
    ST_X(ST_Centroid({g})) AS centroid_x, ST_Y(ST_Centroid({g})) AS centroid_y,
    ST_Area(e.geog) AS area_ellipsoid, ST_Length(e.geog) AS length_ellipsoid,
    ST_Perimeter(e.geog) AS perimeter_ellipsoid";

/// `geog` is NULL when PostGIS cannot place the CRS on the WGS84 ellipsoid.
pub(super) const GEOGRAPHY_SQL: &str = "CROSS JOIN LATERAL (SELECT CASE
        WHEN {g} IS NULL OR ST_IsEmpty({g}) THEN NULL
        WHEN ST_SRID({g})=4326 THEN {g}::geography
        WHEN EXISTS (SELECT 1 FROM public.spatial_ref_sys s WHERE s.srid=ST_SRID({g})
                     AND s.proj4text IS NOT NULL AND s.proj4text<>'')
          THEN ST_Transform({g},4326)::geography END AS geog) e";

pub(super) fn metrics_of(row: &sqlx::postgres::PgRow) -> Result<BTreeMap<String, f64>, EditError> {
    let mut out = BTreeMap::new();
    for name in expr::GEOMETRY_VARIABLES {
        if let Some(value) = get::<Option<f64>>(row, name)?.filter(|v| v.is_finite()) {
            out.insert((*name).to_owned(), value);
        }
    }
    Ok(out)
}

impl EditScope<'_> {
    async fn rules_row(&mut self) -> Result<(i32, RulesDocument), EditError> {
        let row: Option<(i32, Value)> = sqlx::query_as(
            "SELECT revision, document FROM editing.project_rules
             WHERE organization_id=$1 AND project_id=$2",
        )
        .bind(self.organization_id())
        .bind(self.project_id())
        .fetch_optional(&mut **self.tx_mut())
        .await
        .map_err(db_error)?;
        match row {
            None => Ok((0, RulesDocument::default())),
            Some((revision, document)) => serde_json::from_value(document)
                .map(|d| (revision, d))
                .map_err(|e| EditError::Internal(format!("stored data rules unreadable: {e}"))),
        }
    }

    /// Rules for one source at commit; `None` when it has none. A definition that no longer
    /// matches the schema fails closed instead of silently skipping checks.
    pub(super) async fn source_rules(
        &mut self,
        source_id: Uuid,
        fields: &[FieldDef],
    ) -> Result<Option<Compiled>, EditError> {
        let (_, document) = self.rules_row().await?;
        let Some(section) = document.sources.get(&source_id) else {
            return Ok(None);
        };
        compile_domains(&document)
            .and_then(|domains| compile_source(domains, section, fields))
            .map(Some)
            .map_err(|reason| {
                EditError::conflict(
                    "DATA_RULES_STALE",
                    format!("Quy tắc dữ liệu của lớp không còn khớp schema: {reason}. Người quản lý cần cập nhật quy tắc."),
                )
                .with_details(json!({"draft_preserved": true}))
            })
    }

    /// Commit hook: calculations and checks over every created or updated feature.
    pub(super) async fn enforce_rules(
        &mut self,
        rules: &Compiled,
        prepared: &mut [Prepared],
        fields: &[FieldDef],
        now: &str,
    ) -> Result<(), EditError> {
        let mut metrics: Vec<Option<BTreeMap<String, f64>>> = vec![None; prepared.len()];
        if rules.uses_geometry() {
            let index: Vec<usize> = (0..prepared.len())
                .filter(|&i| prepared[i].after_props.is_some() && prepared[i].after_wkb.is_some())
                .collect();
            let wkbs: Vec<Vec<u8>> = index
                .iter()
                .filter_map(|&i| prepared[i].after_wkb.clone())
                .collect();
            if !wkbs.is_empty() {
                let sql = format!(
                    "SELECT t.i::int AS i, {} FROM unnest($1::bytea[]) WITH ORDINALITY AS t(w, i)
                     CROSS JOIN LATERAL (SELECT ST_GeomFromEWKB(t.w) AS g) a {} ORDER BY t.i",
                    METRICS_SQL.replace("{g}", "a.g"),
                    GEOGRAPHY_SQL.replace("{g}", "a.g")
                );
                let rows = sqlx::query(&sql)
                    .bind(&wkbs)
                    .fetch_all(&mut **self.tx_mut())
                    .await
                    .map_err(db_error)?;
                for row in &rows {
                    let ordinal: i32 = get(row, "i")?;
                    let slot = usize::try_from(ordinal - 1)
                        .ok()
                        .and_then(|k| index.get(k).copied())
                        .ok_or_else(|| EditError::Internal("metrics ordinal".into()))?;
                    metrics[slot] = Some(metrics_of(row)?);
                }
            }
        }
        let mut violations = Vec::new();
        for (item, metric) in prepared.iter_mut().zip(&metrics) {
            if item.op_type == OpType::Delete {
                continue;
            }
            let Some(Value::Object(attrs)) = item.after_props.as_mut() else {
                continue;
            };
            rules.check(
                &item.feature_id,
                attrs,
                fields,
                Some(metric.as_ref().unwrap_or(&BTreeMap::new())),
                now,
                &mut violations,
            );
            if violations.len() >= MAX_COMMIT_VIOLATIONS {
                violations.truncate(MAX_COMMIT_VIOLATIONS);
                break;
            }
        }
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violation_error(violations))
        }
    }

    pub async fn get_rules(&mut self) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        if self.scoped {
            return Err(gis_denied());
        }
        let (revision, document) = self.rules_row().await?;
        Ok(json!({"revision": revision, "document": document}))
    }

    pub async fn put_rules(&mut self, update: RulesUpdate) -> Result<Value, EditError> {
        self.authorize(Permission::Manage).await?;
        if self.scoped {
            return Err(gis_denied());
        }
        let (current, _) = self.rules_row().await?;
        if update.base_revision != current {
            return Err(EditError::conflict(
                "RULES_REVISION_CONFLICT",
                "Quy tắc dữ liệu vừa được người khác thay đổi; tải lại rồi áp dụng lại.",
            )
            .with_details(json!({"current_revision": current})));
        }
        let mut document = update.document;
        let invalid = |reason: String| EditError::validation("INVALID_DATA_RULES", reason);
        compile_domains(&document).map_err(invalid)?;
        let sources: Vec<Uuid> = document.sources.keys().copied().collect();
        let rows = sqlx::query(
            "SELECT s.id, s.lifecycle='active' AS active, s.geometry_family,
                    f.field_id, f.type, f.nullable, f.schema_revision
             FROM spatial.data_sources s
             LEFT JOIN spatial.source_fields f
               ON (f.organization_id,f.project_id,f.source_id)=(s.organization_id,s.project_id,s.id)
              AND f.schema_revision=s.schema_revision
             WHERE s.organization_id=$1 AND s.project_id=$2 AND s.id=ANY($3)
             ORDER BY s.id, f.ordinal",
        )
        .bind(self.organization_id())
        .bind(self.project_id())
        .bind(&sources)
        .fetch_all(&mut **self.tx_mut())
        .await
        .map_err(db_error)?;
        let mut families: BTreeMap<Uuid, String> = BTreeMap::new();
        let mut fields: BTreeMap<Uuid, Vec<FieldDef>> = BTreeMap::new();
        let mut retired = BTreeSet::new();
        for row in &rows {
            let id: Uuid = get(row, "id")?;
            if !get::<bool>(row, "active")? {
                retired.insert(id);
                continue;
            }
            families.insert(
                id,
                get::<Option<String>>(row, "geometry_family")?.unwrap_or_default(),
            );
            let entry = fields.entry(id).or_default();
            if let Some(field_id) = get::<Option<String>>(row, "field_id")? {
                entry.push(FieldDef {
                    field_id,
                    field_type: get::<Option<String>>(row, "type")?.unwrap_or_default(),
                    nullable: get::<Option<bool>>(row, "nullable")?.unwrap_or(true),
                    schema_revision: get::<Option<String>>(row, "schema_revision")?
                        .unwrap_or_default(),
                });
            }
        }
        // The panel always sends the whole document and cannot edit a deleted layer's section:
        // drop it (retirement is final) instead of refusing every later save. Unknown or
        // foreign layers are still refused below.
        document.sources.retain(|id, _| !retired.contains(id));
        let encoded = serde_json::to_value(&document)
            .map_err(|e| EditError::Internal(format!("rules encode: {e}")))?;
        if encoded.to_string().len() > MAX_DOCUMENT_BYTES {
            return Err(invalid("tài liệu quy tắc vượt 1 MiB".to_owned()));
        }
        for (source, section) in &document.sources {
            let (Some(source_fields), Some(family)) = (fields.get(source), families.get(source))
            else {
                return Err(invalid(format!(
                    "lớp {source} không tồn tại hoặc không hoạt động"
                )));
            };
            let domains = compile_domains(&document).map_err(invalid)?;
            let compiled = compile_source(domains, section, source_fields)
                .map_err(|reason| invalid(format!("lớp {source}: {reason}")))?;
            for rule in &compiled.topology {
                let polygon_only = matches!(
                    rule.kind.as_str(),
                    "must_not_overlap" | "must_not_have_gaps"
                );
                let line_only = rule.kind == "endpoints_must_be_snapped";
                if (polygon_only && family != "Polygon") || (line_only && family != "LineString") {
                    return Err(invalid(format!(
                        "quy tắc topology '{}' không áp dụng cho hình học {family}",
                        rule.id
                    )));
                }
                if let Some(reference) = rule.reference_source_id {
                    let ok: bool = sqlx::query_scalar(REFERENCE_SQL)
                        .bind(self.organization_id())
                        .bind(self.project_id())
                        .bind(reference)
                        .bind(source)
                        .fetch_one(&mut **self.tx_mut())
                        .await
                        .map_err(db_error)?;
                    if !ok || reference == *source {
                        return Err(invalid(format!(
                            "quy tắc topology '{}': lớp tham chiếu phải là lớp vùng khác trong dự án, cùng CRS lưu trữ",
                            rule.id
                        )));
                    }
                }
            }
        }
        let revision = current + 1;
        let (org, project, actor) = (self.organization_id(), self.project_id(), self.actor_id());
        sqlx::query(
            "INSERT INTO editing.project_rules
                 (organization_id, project_id, revision, document, updated_by, updated_at)
             VALUES ($1, $2, $3, $4, $5, clock_timestamp())
             ON CONFLICT (organization_id, project_id) DO UPDATE
               SET revision=EXCLUDED.revision, document=EXCLUDED.document,
                   updated_by=EXCLUDED.updated_by, updated_at=EXCLUDED.updated_at",
        )
        .bind(org)
        .bind(project)
        .bind(revision)
        .bind(&encoded)
        .bind(actor)
        .execute(&mut **self.tx_mut())
        .await
        .map_err(db_error)?;
        let label = self.display_name().to_owned();
        let kind = self.actor_kind();
        sqlx::query(
            "INSERT INTO audit.audit_events
                 (id,organization_id,actor_type,actor_id,actor_display_snapshot,action,
                  resource_type,resource_id,outcome,metadata,created_at)
             VALUES ($1,$2,$3,$4,$5,'editing.rules.update','project',$6,'success',$7,$8)",
        )
        .bind(Uuid::new_v4())
        .bind(org)
        .bind(kind)
        .bind(actor)
        .bind(label)
        .bind(project)
        .bind(json!({
            "revision": revision,
            "domains": document.domains.len(),
            "sources": document.sources.len(),
            "dropped_retired_sources": retired,
        }))
        .bind(Timestamp::now().trunc_subsecs(6))
        .execute(&mut **self.tx_mut())
        .await
        .map_err(db_error)?;
        Ok(json!({"revision": revision, "document": encoded}))
    }

    /// Read-only audit of existing features against the saved rules, including calculated
    /// fields whose stored value is out of date.
    pub async fn rule_violations(&mut self, source_id: Uuid) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        if self.scoped {
            return Err(gis_denied());
        }
        let fields = self.load_fields(source_id).await?;
        let Some(rules) = self.source_rules(source_id, &fields).await? else {
            return Ok(
                json!({"source_id": source_id, "scanned": 0, "truncated": false, "items": []}),
            );
        };
        let geometry = rules.uses_geometry();
        let sql = format!(
            "SELECT f.feature_id, f.attributes{} FROM spatial.reference_features f {}
             WHERE f.organization_id=$1 AND f.project_id=$2 AND f.source_id=$3
             ORDER BY f.feature_id LIMIT $4",
            if geometry {
                format!(", {}", METRICS_SQL.replace("{g}", "f.geometry"))
            } else {
                String::new()
            },
            if geometry {
                GEOGRAPHY_SQL.replace("{g}", "f.geometry")
            } else {
                String::new()
            },
        );
        let rows = sqlx::query(&sql)
            .bind(self.organization_id())
            .bind(self.project_id())
            .bind(source_id)
            .bind(AUDIT_MAX_FEATURES + 1)
            .fetch_all(&mut **self.tx_mut())
            .await
            .map_err(db_error)?;
        let truncated = rows.len() > AUDIT_MAX_FEATURES as usize;
        let now = expr::now_rfc3339(Timestamp::now().into());
        let mut items = Vec::new();
        for row in rows.iter().take(AUDIT_MAX_FEATURES as usize) {
            let feature_id: String = get(row, "feature_id")?;
            let Value::Object(stored) = get::<Value>(row, "attributes")? else {
                continue;
            };
            let metrics = if geometry {
                Some(metrics_of(row)?)
            } else {
                None
            };
            let mut attrs = stored.clone();
            rules.check(
                &feature_id,
                &mut attrs,
                &fields,
                Some(metrics.as_ref().unwrap_or(&BTreeMap::new())),
                &now,
                &mut items,
            );
            for rule in &rules.rules {
                if let RuleKind::Calculation(target) = &rule.kind {
                    let (before, after) = (stored.get(target), attrs.get(target));
                    if !py_eq(
                        before.unwrap_or(&Value::Null),
                        after.unwrap_or(&Value::Null),
                    ) {
                        items.push(Violation {
                            feature_id: feature_id.clone(),
                            rule: rule.id.clone(),
                            field: Some(target.clone()),
                            message: format!(
                                "giá trị lưu {} khác giá trị tính {}",
                                before.map_or("NULL".to_owned(), display),
                                after.map_or("NULL".to_owned(), display)
                            ),
                        });
                    }
                }
            }
            if items.len() >= AUDIT_MAX_ITEMS {
                break;
            }
        }
        let listed_all = items.len() < AUDIT_MAX_ITEMS;
        items.truncate(AUDIT_MAX_ITEMS);
        Ok(json!({
            "source_id": source_id,
            "scanned": rows.len().min(AUDIT_MAX_FEATURES as usize),
            "truncated": truncated || !listed_all,
            "items": items,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(id: &str, field_type: &str, nullable: bool) -> FieldDef {
        FieldDef {
            field_id: id.to_owned(),
            field_type: field_type.to_owned(),
            nullable,
            schema_revision: "s1".to_owned(),
        }
    }

    fn parcel_fields() -> Vec<FieldDef> {
        vec![
            field("loai_dat", "text", true),
            field("dien_tich", "decimal", true),
            field("so_to", "integer", true),
            field("ghi_chu", "text", true),
        ]
    }

    fn parcel_rules() -> Compiled {
        let document: RulesDocument = serde_json::from_value(json!({
            "domains": [
                {"id": "loai_dat", "name": "Loại đất", "field_type": "text", "kind": "coded",
                 "codes": [{"code": "ONT", "label": "Đất ở nông thôn"}, {"code": "ODT", "label": "Đất ở đô thị"},
                           {"code": "LUC"}, {"code": "CLN"}, {"code": "RSX"}]},
                {"id": "to_ban_do", "name": "Tờ bản đồ", "field_type": "integer", "kind": "range", "min": 1, "max": 500},
                {"id": "ghi_chu_o", "name": "Ghi chú đất ở", "field_type": "text", "kind": "coded",
                 "codes": [{"code": "ổn định"}]}
            ],
            "sources": {"00000000-0000-0000-0000-000000000001": {
                "field_domains": {"loai_dat": "loai_dat", "so_to": "to_ban_do"},
                "subtype": {"field": "loai_dat", "values": [
                    {"code": "ONT", "defaults": {"ghi_chu": "ổn định"}, "domains": {"ghi_chu": "ghi_chu_o"}},
                    {"code": "ODT"}, {"code": "LUC"}, {"code": "CLN"}, {"code": "RSX"}]},
                "attribute_rules": [
                    {"id": "dt", "name": "Diện tích", "kind": "calculation", "field": "dien_tich", "expression": "round($area, 2)"},
                    {"id": "dt_duong", "name": "Diện tích dương", "kind": "constraint", "expression": "\"dien_tich\" > 0", "message": "Diện tích phải lớn hơn 0"}
                ]
            }}
        }))
        .expect("document");
        let source = Uuid::from_u128(1);
        compile_source(
            compile_domains(&document).expect("domains"),
            &document.sources[&source],
            &parcel_fields(),
        )
        .expect("compiled")
    }

    fn run(rules: &Compiled, attrs: Value, area: f64) -> (Map<String, Value>, Vec<Violation>) {
        let Value::Object(mut attrs) = attrs else {
            panic!("object")
        };
        let metrics = BTreeMap::from([("area".to_owned(), area)]);
        let mut out = Vec::new();
        rules.check(
            "f1",
            &mut attrs,
            &parcel_fields(),
            Some(&metrics),
            "2026-12-05T00:00:00Z",
            &mut out,
        );
        (attrs, out)
    }

    #[test]
    fn valid_parcel_gets_calculated_area() {
        let rules = parcel_rules();
        let (attrs, violations) = run(
            &rules,
            json!({"loai_dat": "ODT", "so_to": 12, "dien_tich": null, "ghi_chu": null}),
            152.456,
        );
        assert!(violations.is_empty(), "{violations:?}");
        assert_eq!(attrs["dien_tich"], json!("152.46"));
    }

    #[test]
    fn domain_subtype_range_and_constraint_violations_are_reported() {
        let rules = parcel_rules();
        let (_, v) = run(
            &rules,
            json!({"loai_dat": "XYZ", "so_to": 900, "dien_tich": null, "ghi_chu": null}),
            0.0,
        );
        let names: Vec<&str> = v.iter().map(|v| v.rule.as_str()).collect();
        assert_eq!(
            names,
            ["subtype", "domain:loai_dat", "domain:to_ban_do", "dt_duong"]
        );
        assert_eq!(v[3].message, "Diện tích phải lớn hơn 0");
        // A subtype overrides the field domain of `ghi_chu`.
        let (_, v) = run(
            &rules,
            json!({"loai_dat": "ONT", "so_to": 1, "dien_tich": null, "ghi_chu": "khác"}),
            10.0,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].rule, "domain:ghi_chu_o");
    }

    #[test]
    fn subtype_defaults_fill_absent_or_null_fields_on_create() {
        let rules = parcel_rules();
        let props = json!({"loai_dat": "ONT", "ghi_chu": null});
        let filled = rules.with_defaults(props.as_object()).expect("defaults");
        assert_eq!(filled["ghi_chu"], json!("ổn định"));
        let other = json!({"loai_dat": "ODT"});
        assert_eq!(
            rules
                .with_defaults(other.as_object())
                .expect("same")
                .get("ghi_chu"),
            None
        );
    }

    #[test]
    fn invalid_definitions_are_refused() {
        let fields = parcel_fields();
        let compile = |doc: Value| {
            let document: RulesDocument = serde_json::from_value(doc)?;
            Ok::<_, serde_json::Error>(compile_domains(&document).and_then(|d| {
                document
                    .sources
                    .values()
                    .next()
                    .map_or(Ok(()), |s| compile_source(d, s, &fields).map(|_| ()))
            }))
        };
        let source = "00000000-0000-0000-0000-000000000001";
        let cases = [
            json!({"domains": [{"id": "a", "name": "A", "field_type": "text", "kind": "coded", "codes": [{"code": "X"}, {"code": "X"}]}]}),
            json!({"domains": [{"id": "a", "name": "A", "field_type": "integer", "kind": "range", "min": 5, "max": 1}]}),
            json!({"domains": [{"id": "a", "name": "A", "field_type": "boolean", "kind": "coded", "codes": [{"code": true}]}]}),
            json!({"domains": [{"id": "a", "name": "A", "field_type": "text", "kind": "coded", "codes": [{"code": "X"}]}],
                   "sources": {source: {"field_domains": {"so_to": "a"}}}}),
            json!({"sources": {source: {"field_domains": {"khong_co": "a"}}}}),
            json!({"sources": {source: {"attribute_rules": [{"id": "r", "name": "R", "kind": "constraint", "expression": "\"khong_co\" > 1"}]}}}),
            json!({"sources": {source: {"attribute_rules": [{"id": "r", "name": "R", "kind": "calculation", "expression": "1"}]}}}),
            json!({"sources": {source: {"topology_rules": [{"id": "t", "kind": "must_be_covered_by"}]}}}),
        ];
        for case in cases {
            assert!(
                matches!(compile(case.clone()), Ok(Err(_))),
                "accepted {case}"
            );
        }
        assert!(compile(json!({"unknown": 1})).is_err());
    }

    #[test]
    fn decimal_order_is_exact() {
        assert_eq!(cmp_decimal("-1.5", "-1.25"), Ordering::Less);
        assert_eq!(cmp_decimal("10", "9.999"), Ordering::Greater);
        assert_eq!(cmp_decimal("0.1", "0.10"), Ordering::Equal);
        assert_eq!(
            cmp_decimal("12345678901234567890.1", "12345678901234567890.09"),
            Ordering::Greater
        );
    }
}
