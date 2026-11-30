use super::{invalid, ApiError};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

const MAX_CHARS: usize = 200;
const MAX_INPUT_BYTES: usize = 16 * MAX_CHARS;

pub(super) fn normalize(raw: &str, minimum: usize) -> Result<String, ApiError> {
    let term = raw.trim();
    // Bound work before Unicode composition, including long decomposed inputs.
    if term.len() > MAX_INPUT_BYTES || term.chars().any(char::is_control) {
        return Err(invalid("Invalid search text."));
    }
    let normalized: String = term
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect();
    if !(minimum..=MAX_CHARS).contains(&normalized.chars().count())
        || !normalized.chars().any(char::is_alphanumeric)
    {
        return Err(invalid(&format!(
            "Search must contain {minimum}–{MAX_CHARS} characters."
        )));
    }

    let expanded = normalized
        .split(',')
        .map(str::trim)
        .map(expand_component)
        .collect::<Vec<_>>()
        .join(", ");
    if expanded.chars().count() <= MAX_CHARS {
        Ok(expanded)
    } else {
        Ok(normalized)
    }
}

fn alias_key(value: &str) -> String {
    value
        .nfd()
        .filter(|ch| !is_combining_mark(*ch) && *ch != '.' && !ch.is_whitespace())
        .map(|ch| match ch {
            'đ' | 'Đ' => 'd',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

fn city_alias(key: &str) -> Option<&'static str> {
    match key {
        "hcm" | "tphcm" | "tphochiminh" | "thanhphohochiminh" | "hochiminh" | "hochiminhcity" => {
            Some("Hồ Chí Minh")
        }
        "hanoi" | "tphanoi" | "thanhphohanoi" => Some("Hà Nội"),
        "danang" | "tpdanang" | "thanhphodanang" => Some("Đà Nẵng"),
        "haiphong" | "tphaiphong" | "thanhphohaiphong" => Some("Hải Phòng"),
        "cantho" | "tpcantho" | "thanhphocantho" => Some("Cần Thơ"),
        "hue" | "tphue" | "thanhphohue" => Some("Huế"),
        _ => None,
    }
}

fn expand_component(component: &str) -> String {
    if let Some(name) = city_alias(&alias_key(component)) {
        return name.to_owned();
    }

    // A complete city designator at the end can follow a street without a comma.
    // Bare municipality names in street text can also be part of the street name.
    for (index, _) in component.match_indices(' ').rev().take(5) {
        let suffix = &component[index + 1..];
        let key = alias_key(suffix);
        if key.starts_with("tp") || key.starts_with("thanhpho") {
            if let Some(name) = city_alias(&key) {
                return format!("{}, {name}", &component[..index]);
            }
        }
    }
    component.to_owned()
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn accents_and_unaccented_city_aliases_share_a_query() {
        for name in ["TP. H.C.M.", "hcm", "Ho Chi Minh City", "Hồ Chí Minh"] {
            assert_eq!(normalize(name, 3).unwrap(), "Hồ Chí Minh");
        }
        for (term, city) in [
            ("TP. DA NANG", "Đà Nẵng"),
            ("Ha Noi", "Hà Nội"),
            ("thanh pho Can Tho", "Cần Thơ"),
            ("TP. Hải Phòng", "Hải Phòng"),
            ("HUE", "Huế"),
        ] {
            assert_eq!(normalize(term, 3).unwrap(), city);
        }
    }

    #[test]
    fn canonicalizes_unicode_and_keeps_street_and_historical_names() {
        assert_eq!(
            normalize("  12\u{a0}  Nguye\u{302}\u{303}n Huệ , TP.HCM  ", 3).unwrap(),
            "12 Nguyễn Huệ, Hồ Chí Minh"
        );
        assert_eq!(
            normalize("12 Nguyễn Huệ TP. HCM", 3).unwrap(),
            "12 Nguyễn Huệ, Hồ Chí Minh"
        );
        for term in [
            "phố Huế",
            "Bảo tàng Sài Gòn",
            "Thừa Thiên Huế",
            "12 Đường A/B",
        ] {
            assert_eq!(normalize(term, 3).unwrap(), term);
        }
    }

    #[test]
    fn rejects_controls_and_preserves_normalized_bounds() {
        assert!(normalize("12\tA", 2).is_err());
        assert!(normalize("Đa", 3).is_err());
        assert!(normalize(", ,", 3).is_err());
        assert!(normalize(&"ế".repeat(201), 3).is_err());
        assert!(normalize(&"\u{301}".repeat(2000), 3).is_err());
        assert_eq!(
            normalize(&"e\u{302}\u{301}".repeat(200), 3).unwrap(),
            "ế".repeat(200)
        );
        let near_limit = format!("{}, HCM", "a".repeat(195));
        assert_eq!(normalize(&near_limit, 3).unwrap(), near_limit);
    }
}
