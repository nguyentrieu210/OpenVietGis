//! UTC instants on the `time` crate, with the wire formats the chrono-based code
//! produced. serde writes RFC 3339 with `Z` and 0, 3, 6 or 9 fraction digits,
//! and reads the relaxed forms listed on [`Timestamp::from_str`].

use std::fmt;
use std::ops::{Add, AddAssign, Sub, SubAssign};
use std::str::FromStr;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
pub use time::Duration;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

/// Fraction digits written by [`Timestamp::to_rfc3339_opts`], as chrono's `SecondsFormat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondsFormat {
    /// No fraction.
    Secs,
    /// Six digits, truncated.
    Micros,
    /// None, 3, 6 or 9 digits: the shortest exact one.
    AutoSi,
}

/// A UTC instant with nanosecond precision.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(OffsetDateTime);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid RFC 3339 timestamp")]
pub struct ParseError;

impl Timestamp {
    pub const UNIX_EPOCH: Self = Self(OffsetDateTime::UNIX_EPOCH);

    #[must_use]
    pub fn now() -> Self {
        Self(OffsetDateTime::now_utc())
    }

    /// `None` outside the years -999999..=999999.
    #[must_use]
    pub fn from_unix_millis(millis: i64) -> Option<Self> {
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(millis) * 1_000_000)
            .ok()
            .map(Self)
    }

    #[must_use]
    pub fn year(self) -> i32 {
        self.0.year()
    }

    /// Nanoseconds within the second.
    #[must_use]
    pub fn nanosecond(self) -> u32 {
        self.0.nanosecond()
    }

    /// chrono's `trunc_subsecs`: drops fraction digits past `digits`.
    #[must_use]
    pub fn trunc_subsecs(self, digits: u16) -> Self {
        let span = 10u32.pow(9 - u32::from(digits.min(9)));
        Self(self.0 - Duration::nanoseconds(i64::from(self.0.nanosecond() % span)))
    }

    /// chrono's `DateTime::<Utc>::to_rfc3339_opts`.
    #[must_use]
    pub fn to_rfc3339_opts(self, format: SecondsFormat, use_z: bool) -> String {
        let t = self.0;
        let year = t.year();
        let mut out = if (0..=9999).contains(&year) {
            format!("{year:04}")
        } else {
            format!("{year:+05}")
        };
        out.push_str(&format!(
            "-{:02}-{:02}T{:02}:{:02}:{:02}",
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute(),
            t.second()
        ));
        let nanos = t.nanosecond();
        match format {
            SecondsFormat::Secs => {}
            SecondsFormat::Micros => out.push_str(&format!(".{:06}", nanos / 1_000)),
            SecondsFormat::AutoSi if nanos == 0 => {}
            SecondsFormat::AutoSi if nanos % 1_000_000 == 0 => {
                out.push_str(&format!(".{:03}", nanos / 1_000_000));
            }
            SecondsFormat::AutoSi if nanos % 1_000 == 0 => {
                out.push_str(&format!(".{:06}", nanos / 1_000));
            }
            SecondsFormat::AutoSi => out.push_str(&format!(".{nanos:09}")),
        }
        out.push_str(if use_z { "Z" } else { "+00:00" });
        out
    }

    /// chrono's `to_rfc3339`: `AutoSi` digits and `+00:00`.
    #[must_use]
    pub fn to_rfc3339(self) -> String {
        self.to_rfc3339_opts(SecondsFormat::AutoSi, false)
    }

    /// Python `datetime.isoformat()` of a UTC datetime: `+00:00`, with six
    /// fraction digits unless the microseconds are zero.
    #[must_use]
    pub fn isoformat(self) -> String {
        let format = if self.0.microsecond() == 0 {
            SecondsFormat::Secs
        } else {
            SecondsFormat::Micros
        };
        self.to_rfc3339_opts(format, false)
    }

    /// chrono's `DateTime::parse_from_rfc3339`, converted to UTC, except
    /// that leap second 60 is refused.
    ///
    /// # Errors
    /// Returns [`ParseError`] when `s` is not a strict RFC 3339 timestamp.
    pub fn parse_rfc3339(s: &str) -> Result<Self, ParseError> {
        parse(s, false).ok_or(ParseError)
    }
}

impl FromStr for Timestamp {
    type Err = ParseError;

    /// chrono's relaxed `DateTime` parsing, as its serde used: RFC 3339 plus
    /// surrounding and pre-offset whitespace, a `UTC` suffix, and an offset
    /// colon that may be missing or a space.
    fn from_str(s: &str) -> Result<Self, ParseError> {
        // shortcut: chrono also took unpadded fields, spaces inside the date or
        // time, signed or 5+ digit years and leap second 60; add them if a client
        // turns out to send them.
        parse(s, true).ok_or(ParseError)
    }
}

fn parse(s: &str, relaxed: bool) -> Option<Timestamp> {
    let s = if relaxed { s.trim() } else { s };
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<u32> {
        let part = b.get(from..from + len)?;
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let at = |i: usize, allowed: &[u8]| b.get(i).is_some_and(|c| allowed.contains(c));
    if !(at(4, b"-") && at(7, b"-") && at(10, b"Tt ") && at(13, b":") && at(16, b":")) {
        return None;
    }
    let [year, month, day, hour, minute, second] = [
        num(0, 4)?,
        num(5, 2)?,
        num(8, 2)?,
        num(11, 2)?,
        num(14, 2)?,
        num(17, 2)?,
    ];
    // Bytes 0..19 are ASCII, so 19 is a char boundary.
    let mut rest = &s[19..];
    let mut nanos = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        // Digits past the ninth are dropped, as chrono does.
        let kept = digits.min(9);
        nanos = fraction.as_bytes()[..kept]
            .iter()
            .fold(0, |n, d| n * 10 + u32::from(d - b'0'))
            * 10u32.pow(9 - kept as u32);
        rest = &fraction[digits..];
    }
    if relaxed {
        rest = rest.trim_start();
    }
    let offset = if relaxed && rest.get(..3).is_some_and(|z| z.eq_ignore_ascii_case("UTC")) {
        rest = &rest[3..];
        0
    } else if let Some(after) = rest.strip_prefix(['Z', 'z']) {
        rest = after;
        0
    } else {
        let (negative, after) = if let Some(after) = rest.strip_prefix('+') {
            (false, after)
        } else {
            (true, rest.strip_prefix(['-', '\u{2212}'])?)
        };
        let two = |v: &str| -> Option<i32> {
            let d = v.as_bytes().get(..2)?;
            d.iter()
                .all(u8::is_ascii_digit)
                .then(|| i32::from(d[0] - b'0') * 10 + i32::from(d[1] - b'0'))
        };
        let hours = two(after)?;
        let after = &after[2..];
        let after = if relaxed {
            after.trim_start_matches(|c: char| c == ':' || c.is_whitespace())
        } else {
            after.strip_prefix(':')?
        };
        let minutes = two(after).filter(|m| *m < 60)?;
        rest = &after[2..];
        let seconds = hours * 3600 + minutes * 60;
        if negative {
            -seconds
        } else {
            seconds
        }
    };
    // chrono's FixedOffset bound.
    if !rest.is_empty() || offset.abs() >= 86_400 {
        return None;
    }
    let date = Date::from_calendar_date(
        i32::try_from(year).ok()?,
        Month::try_from(u8::try_from(month).ok()?).ok()?,
        u8::try_from(day).ok()?,
    )
    .ok()?;
    let time = Time::from_hms_nano(
        u8::try_from(hour).ok()?,
        u8::try_from(minute).ok()?,
        u8::try_from(second).ok()?,
        nanos,
    )
    .ok()?;
    PrimitiveDateTime::new(date, time)
        .assume_offset(UtcOffset::from_whole_seconds(offset).ok()?)
        .checked_to_offset(UtcOffset::UTC)
        .map(Timestamp)
}

impl fmt::Debug for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339_opts(SecondsFormat::AutoSi, true))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_rfc3339_opts(SecondsFormat::AutoSi, true))
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = Timestamp;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an RFC 3339 timestamp")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Timestamp, E> {
                v.parse().map_err(E::custom)
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

impl Add<Duration> for Timestamp {
    type Output = Self;
    fn add(self, rhs: Duration) -> Self {
        Self(self.0 + rhs)
    }
}

impl Sub<Duration> for Timestamp {
    type Output = Self;
    fn sub(self, rhs: Duration) -> Self {
        Self(self.0 - rhs)
    }
}

impl Sub for Timestamp {
    type Output = Duration;
    fn sub(self, rhs: Self) -> Duration {
        self.0 - rhs.0
    }
}

impl AddAssign<Duration> for Timestamp {
    fn add_assign(&mut self, rhs: Duration) {
        self.0 += rhs;
    }
}

impl SubAssign<Duration> for Timestamp {
    fn sub_assign(&mut self, rhs: Duration) {
        self.0 -= rhs;
    }
}

impl From<Timestamp> for OffsetDateTime {
    fn from(value: Timestamp) -> Self {
        value.0
    }
}

// Bridge for crates not yet moved off chrono; it goes with the chrono dependency.
impl From<chrono::DateTime<chrono::Utc>> for Timestamp {
    fn from(value: chrono::DateTime<chrono::Utc>) -> Self {
        Self(
            OffsetDateTime::UNIX_EPOCH
                .saturating_add(Duration::seconds(value.timestamp()))
                .saturating_add(Duration::nanoseconds(i64::from(
                    value.timestamp_subsec_nanos(),
                ))),
        )
    }
}

impl From<Timestamp> for chrono::DateTime<chrono::Utc> {
    fn from(value: Timestamp) -> Self {
        Self::from_timestamp(value.0.unix_timestamp(), value.0.nanosecond())
            .expect("time's year range is inside chrono's")
    }
}

#[cfg(feature = "sqlx")]
mod pg {
    use sqlx::encode::IsNull;
    use sqlx::error::BoxDynError;
    use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo, PgValueRef};
    use sqlx::{Decode, Encode, Postgres, Type};
    use time::{OffsetDateTime, UtcOffset};

    use super::Timestamp;

    impl Type<Postgres> for Timestamp {
        fn type_info() -> PgTypeInfo {
            <OffsetDateTime as Type<Postgres>>::type_info()
        }
    }

    impl Encode<'_, Postgres> for Timestamp {
        fn encode_by_ref(&self, buf: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
            Encode::<Postgres>::encode_by_ref(&self.0, buf)
        }

        fn size_hint(&self) -> usize {
            Encode::<Postgres>::size_hint(&self.0)
        }
    }

    impl<'r> Decode<'r, Postgres> for Timestamp {
        fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
            let at = <OffsetDateTime as Decode<Postgres>>::decode(value)?;
            Ok(Timestamp(
                at.checked_to_offset(UtcOffset::UTC)
                    .ok_or("timestamp outside the supported years")?,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, FixedOffset, Utc};

    use super::*;

    fn chrono_at(secs: i64, nanos: u32) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, nanos).unwrap()
    }

    const SECONDS: [i64; 6] = [
        0,
        1_765_031_394,   // 2025-12-06
        951_782_400,     // 2000-02-29
        -62_167_219_200, // 0000-01-01
        253_402_300_799, // 9999-12-31T23:59:59
        -62_198_755_200, // -0001-01-01
    ];
    const NANOS: [u32; 8] = [
        0,
        1,
        120_000_000,
        123_000_000,
        123_400_000,
        123_456_000,
        123_456_789,
        999_999_999,
    ];

    #[test]
    fn formats_like_chrono() {
        let far = |year| {
            chrono::NaiveDate::from_ymd_opt(year, 3, 1)
                .and_then(|d| d.and_hms_opt(4, 5, 6))
                .unwrap()
                .and_utc()
                .timestamp()
        };
        for secs in SECONDS
            .into_iter()
            .chain([far(12_000), far(-5_000), far(262_000)])
        {
            for nanos in NANOS {
                let c = chrono_at(secs, nanos);
                let t = Timestamp::from(c);
                for (ours, theirs) in [
                    (SecondsFormat::Secs, chrono::SecondsFormat::Secs),
                    (SecondsFormat::Micros, chrono::SecondsFormat::Micros),
                    (SecondsFormat::AutoSi, chrono::SecondsFormat::AutoSi),
                ] {
                    for z in [true, false] {
                        assert_eq!(t.to_rfc3339_opts(ours, z), c.to_rfc3339_opts(theirs, z));
                    }
                }
                assert_eq!(
                    serde_json::to_string(&t).unwrap(),
                    serde_json::to_string(&c).unwrap()
                );
                assert_eq!(format!("{t:?}"), format!("{c:?}"));
                assert_eq!(t.to_rfc3339(), c.to_rfc3339());
                assert_eq!(chrono::DateTime::<Utc>::from(t), c);
                for digits in [0, 3, 6, 9] {
                    use chrono::SubsecRound;
                    assert_eq!(
                        t.trunc_subsecs(digits),
                        Timestamp::from(c.trunc_subsecs(digits))
                    );
                }
            }
        }
    }

    #[test]
    fn isoformat_matches_python() {
        let t = |s: &str| Timestamp::parse_rfc3339(s).unwrap().isoformat();
        assert_eq!(t("2026-11-26T01:02:03Z"), "2026-11-26T01:02:03+00:00");
        assert_eq!(
            t("2026-11-26T01:02:03.000999Z"),
            "2026-11-26T01:02:03.000999+00:00"
        );
        assert_eq!(
            t("2026-11-26T01:02:03.0000009Z"),
            "2026-11-26T01:02:03+00:00"
        );
        assert_eq!(
            t("2026-11-26T01:02:03.12+07:00"),
            "2026-11-25T18:02:03.120000+00:00"
        );
    }

    const INPUTS: &[&str] = &[
        "2026-12-06T15:49:54Z",
        "2026-12-06t15:49:54z",
        "2026-12-06 15:49:54Z",
        "2026-12-06T15:49:54.1Z",
        "2026-12-06T15:49:54.123456789123Z",
        "2026-12-06T15:49:54.Z",
        "2026-12-06T15:49:54+07:00",
        "2026-12-06T15:49:54-09:30",
        "2026-12-06T15:49:54\u{2212}02:00",
        "2026-12-06T15:49:54+0700",
        "2026-12-06T15:49:54+07 00",
        "2026-12-06T15:49:54+07",
        "2026-12-06T15:49:54+07:60",
        "2026-12-06T15:49:54+23:59",
        "2026-12-06T15:49:54+24:00",
        "2026-12-06T15:49:54 +07:00",
        "2026-12-06T15:49:54 UTC",
        "2026-12-06T15:49:54utc",
        " 2026-12-06T15:49:54Z ",
        "2026-12-06T15:49:54",
        "2026-12-06T15:49:54Zx",
        "2026-02-29T00:00:00Z",
        "2024-02-29T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-12-06T24:00:00Z",
        "2026-12-06T23:60:00Z",
        "0000-01-01T00:00:00Z",
        "2026-12-06",
        "",
        "2026-12-06T15:49:54Z\u{e9}",
        "2026-12-06T15:49:54+0\u{e9}:00",
    ];
    /// chrono accepts these; we do not (see the shortcut on `from_str`).
    const ONLY_CHRONO_RELAXED: &[&str] = &[
        "2026-12-6T15:49:54Z",
        "2026-12-06T5:49:54Z",
        "2026-12-06T15:49:5Z",
        "2026 -12-06T15:49:54Z",
        "+12026-12-06T15:49:54Z",
        "2026-12-06T23:59:60Z",
    ];

    fn nanos(c: Result<DateTime<FixedOffset>, chrono::ParseError>) -> Option<(i64, u32)> {
        c.ok().map(|d| (d.timestamp(), d.timestamp_subsec_nanos()))
    }

    fn ours(t: Result<Timestamp, ParseError>) -> Option<(i64, u32)> {
        t.ok().map(|t| {
            let t = OffsetDateTime::from(t);
            (t.unix_timestamp(), t.nanosecond())
        })
    }

    #[test]
    fn parses_like_chrono() {
        for s in INPUTS {
            assert_eq!(
                ours(Timestamp::parse_rfc3339(s)),
                nanos(DateTime::parse_from_rfc3339(s)),
                "strict {s:?}"
            );
            assert_eq!(
                ours(s.parse()),
                nanos(s.parse::<DateTime<FixedOffset>>()),
                "relaxed {s:?}"
            );
            let json = serde_json::to_string(s).unwrap();
            assert_eq!(
                serde_json::from_str::<Timestamp>(&json)
                    .ok()
                    .map(Into::into),
                serde_json::from_str::<DateTime<Utc>>(&json).ok(),
                "serde {s:?}"
            );
        }
        for s in ONLY_CHRONO_RELAXED {
            assert!(s.parse::<DateTime<FixedOffset>>().is_ok(), "{s:?}");
            assert!(s.parse::<Timestamp>().is_err(), "{s:?}");
        }
    }

    #[test]
    fn arithmetic_and_order() {
        let a = Timestamp::parse_rfc3339("2026-12-06T00:00:00Z").unwrap();
        let b = a + Duration::days(1);
        assert!(b > a);
        assert_eq!(b - a, Duration::days(1));
        assert_eq!(b - Duration::hours(24), a);
        assert_eq!(Timestamp::from_unix_millis(1_000).unwrap().year(), 1970);
        assert!(Timestamp::from_unix_millis(i64::MAX).is_none());
    }
}
