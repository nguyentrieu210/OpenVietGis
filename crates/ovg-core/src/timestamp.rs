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

    /// chrono's `timestamp`: whole seconds since the Unix epoch.
    #[must_use]
    pub fn timestamp(self) -> i64 {
        self.0.unix_timestamp()
    }

    /// chrono's `timestamp_millis`: whole milliseconds since the Unix epoch, rounded down.
    #[must_use]
    pub fn timestamp_millis(self) -> i64 {
        self.0.unix_timestamp() * 1000 + i64::from(self.0.millisecond())
    }

    /// chrono's `timestamp_subsec_micros`.
    #[must_use]
    pub fn timestamp_subsec_micros(self) -> u32 {
        self.0.microsecond()
    }

    /// chrono's `DateTime::from_timestamp`; `nanos` must be below one second.
    #[must_use]
    pub fn from_timestamp(secs: i64, nanos: u32) -> Option<Self> {
        OffsetDateTime::from_unix_timestamp(secs)
            .ok()?
            .replace_nanosecond(nanos)
            .ok()
            .map(Self)
    }

    /// The UTC instant of a calendar date and wall time; `None` when a part is out of range.
    #[must_use]
    pub fn from_ymd_hms_nano(
        year: i32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: u32,
        nano: u32,
    ) -> Option<Self> {
        let date = CalendarDate::from_ymd(year, month, day)?.0;
        let time = Time::from_hms_nano(
            u8::try_from(hour).ok()?,
            u8::try_from(minute).ok()?,
            u8::try_from(second).ok()?,
            nano,
        )
        .ok()?;
        Some(Self(PrimitiveDateTime::new(date, time).assume_utc()))
    }

    #[must_use]
    pub fn checked_sub(self, rhs: Duration) -> Option<Self> {
        self.0.checked_sub(rhs).map(Self)
    }

    /// chrono's `NaiveDateTime::parse_from_str` (see [`strptime`]), read as UTC.
    ///
    /// # Errors
    /// Returns [`ParseError`] when `s` does not match `fmt` or is not a real time.
    pub fn parse_naive_utc(s: &str, fmt: &str) -> Result<Self, ParseError> {
        let f = strptime(s, fmt).ok_or(ParseError)?;
        Self::from_ymd_hms_nano(
            f.year.ok_or(ParseError)?,
            f.month.ok_or(ParseError)?,
            f.day.ok_or(ParseError)?,
            f.hour.ok_or(ParseError)?,
            f.minute.ok_or(ParseError)?,
            f.second.unwrap_or(0),
            f.nanos,
        )
        .ok_or(ParseError)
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

/// A calendar date with chrono `NaiveDate`'s text forms: Display and serde write
/// `YYYY-MM-DD`; serde reads chrono's `%Y-%m-%d` with spaces allowed around the parts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate(Date);

impl CalendarDate {
    #[must_use]
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
        Date::from_calendar_date(year, month, u8::try_from(day).ok()?)
            .ok()
            .map(Self)
    }

    /// chrono's `NaiveDate::parse_from_str` (see [`strptime`]).
    ///
    /// # Errors
    /// Returns [`ParseError`] when `s` does not match `fmt` or is not a real date.
    pub fn parse_from_str(s: &str, fmt: &str) -> Result<Self, ParseError> {
        let f = strptime(s, fmt).ok_or(ParseError)?;
        Self::from_ymd(
            f.year.ok_or(ParseError)?,
            f.month.ok_or(ParseError)?,
            f.day.ok_or(ParseError)?,
        )
        .ok_or(ParseError)
    }

    #[must_use]
    pub fn year(self) -> i32 {
        self.0.year()
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let year = self.0.year();
        if (0..=9999).contains(&year) {
            write!(f, "{year:04}")?;
        } else {
            write!(f, "{year:+05}")?;
        }
        write!(f, "-{:02}-{:02}", u8::from(self.0.month()), self.0.day())
    }
}

impl fmt::Debug for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for CalendarDate {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, ParseError> {
        Self::parse_from_str(s, "%Y -%m -%d ")
    }
}

impl Serialize for CalendarDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CalendarDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = CalendarDate;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a YYYY-MM-DD date")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<CalendarDate, E> {
                v.parse().map_err(E::custom)
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

#[derive(Default)]
struct Fields {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
    hour: Option<u32>,
    minute: Option<u32>,
    second: Option<u32>,
    nanos: u32,
}

/// chrono's `parse_from_str` for `%Y %m %d %H %M %S %.f`, literal characters and
/// spaces (a space matches any whitespace, including none). Numeric fields skip
/// leading whitespace and take 1 to 4 (`%Y`) or 2 digits, as chrono does.
fn strptime(mut s: &str, fmt: &str) -> Option<Fields> {
    // shortcut: chrono also took signed years and second 60; add them if input needs them.
    let mut f = Fields::default();
    let mut rest = fmt;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("%.f") {
            rest = after;
            if let Some(fraction) = s.strip_prefix('.') {
                let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return None;
                }
                let kept = digits.min(9);
                f.nanos = fraction[..kept].parse::<u32>().ok()? * 10u32.pow(9 - kept as u32);
                s = &fraction[digits..];
            }
        } else if let Some(after) = rest.strip_prefix('%') {
            let spec = after.chars().next()?;
            rest = &after[spec.len_utf8()..];
            s = s.trim_start();
            let width = if spec == 'Y' { 4 } else { 2 };
            let digits = s.bytes().take(width).take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return None;
            }
            let value: u32 = s[..digits].parse().ok()?;
            s = &s[digits..];
            match spec {
                'Y' => f.year = Some(i32::try_from(value).ok()?),
                'm' => f.month = Some(value),
                'd' => f.day = Some(value),
                'H' => f.hour = Some(value),
                'M' => f.minute = Some(value),
                'S' => f.second = Some(value),
                _ => return None,
            }
        } else if c.is_whitespace() {
            rest = rest.trim_start();
            s = s.trim_start();
        } else {
            rest = &rest[c.len_utf8()..];
            s = s.strip_prefix(c)?;
        }
    }
    s.is_empty().then_some(f)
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

#[cfg(feature = "sqlx")]
mod pg {
    use sqlx::encode::IsNull;
    use sqlx::error::BoxDynError;
    use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo, PgValueRef};
    use sqlx::{Decode, Encode, Postgres, Type};
    use time::{Date, OffsetDateTime, UtcOffset};

    use super::{CalendarDate, Timestamp};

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

    impl Type<Postgres> for CalendarDate {
        fn type_info() -> PgTypeInfo {
            <Date as Type<Postgres>>::type_info()
        }
    }

    impl Encode<'_, Postgres> for CalendarDate {
        fn encode_by_ref(&self, buf: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
            Encode::<Postgres>::encode_by_ref(&self.0, buf)
        }

        fn size_hint(&self) -> usize {
            Encode::<Postgres>::size_hint(&self.0)
        }
    }

    impl<'r> Decode<'r, Postgres> for CalendarDate {
        fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
            <Date as Decode<Postgres>>::decode(value).map(CalendarDate)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values below were produced by chrono 0.4 (`DateTime<Utc>`,
    // `NaiveDate`, `NaiveDateTime`) before it left the workspace, so the wire
    // formats stay what the chrono-based code wrote and read.

    fn at(secs: i64, nanos: u32) -> Timestamp {
        Timestamp::from_timestamp(secs, nanos).unwrap()
    }

    /// (nanos at 2025-12-06T14:29:54Z, Secs, Micros, AutoSi), all with `Z`.
    const FRACTIONS: [(u32, &str, &str, &str); 8] = [
        (
            0,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.000000Z",
            "2025-12-06T14:29:54Z",
        ),
        (
            1,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.000000Z",
            "2025-12-06T14:29:54.000000001Z",
        ),
        (
            120000000,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.120000Z",
            "2025-12-06T14:29:54.120Z",
        ),
        (
            123000000,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.123000Z",
            "2025-12-06T14:29:54.123Z",
        ),
        (
            123400000,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.123400Z",
            "2025-12-06T14:29:54.123400Z",
        ),
        (
            123456000,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.123456Z",
            "2025-12-06T14:29:54.123456Z",
        ),
        (
            123456789,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.123456Z",
            "2025-12-06T14:29:54.123456789Z",
        ),
        (
            999999999,
            "2025-12-06T14:29:54Z",
            "2025-12-06T14:29:54.999999Z",
            "2025-12-06T14:29:54.999999999Z",
        ),
    ];
    const YEARS: [(i64, &str, &str); 9] = [
        (0, "1970-01-01T00:00:00.123Z", "1970-01-01T00:00:00+00:00"),
        (
            1765031394,
            "2025-12-06T14:29:54.123Z",
            "2025-12-06T14:29:54+00:00",
        ),
        (
            951782400,
            "2000-02-29T00:00:00.123Z",
            "2000-02-29T00:00:00+00:00",
        ),
        (
            -62167219200,
            "0000-01-01T00:00:00.123Z",
            "0000-01-01T00:00:00+00:00",
        ),
        (
            253402300799,
            "9999-12-31T23:59:59.123Z",
            "9999-12-31T23:59:59+00:00",
        ),
        (
            -62198755200,
            "-0001-01-01T00:00:00.123Z",
            "-0001-01-01T00:00:00+00:00",
        ),
        (
            316521403506,
            "+12000-03-01T04:05:06.123Z",
            "+12000-03-01T04:05:06+00:00",
        ),
        (
            -219946823694,
            "-5000-03-01T04:05:06.123Z",
            "-5000-03-01T04:05:06+00:00",
        ),
        (
            8205759403506,
            "+262000-03-01T04:05:06.123Z",
            "+262000-03-01T04:05:06+00:00",
        ),
    ];
    const TRUNC: [(i64, u32, u16, u32); 8] = [
        (1765031394, 123456789, 0, 0),
        (1765031394, 123456789, 3, 123000000),
        (1765031394, 123456789, 6, 123456000),
        (1765031394, 123456789, 9, 123456789),
        (-1, 999999999, 0, 0),
        (-1, 999999999, 3, 999000000),
        (-1, 999999999, 6, 999999000),
        (-1, 999999999, 9, 999999999),
    ];
    /// (input, strict, relaxed): chrono's answers as (unix seconds, nanoseconds).
    const PARSED: &[(&str, Instant, Instant)] = &[
        (
            "2026-12-06T15:49:54Z",
            Some((1796572194, 0)),
            Some((1796572194, 0)),
        ),
        (
            "2026-12-06t15:49:54z",
            Some((1796572194, 0)),
            Some((1796572194, 0)),
        ),
        (
            "2026-12-06 15:49:54Z",
            Some((1796572194, 0)),
            Some((1796572194, 0)),
        ),
        (
            "2026-12-06T15:49:54.1Z",
            Some((1796572194, 100000000)),
            Some((1796572194, 100000000)),
        ),
        (
            "2026-12-06T15:49:54.123456789123Z",
            Some((1796572194, 123456789)),
            Some((1796572194, 123456789)),
        ),
        ("2026-12-06T15:49:54.Z", None, None),
        (
            "2026-12-06T15:49:54+07:00",
            Some((1796546994, 0)),
            Some((1796546994, 0)),
        ),
        (
            "2026-12-06T15:49:54-09:30",
            Some((1796606394, 0)),
            Some((1796606394, 0)),
        ),
        (
            "2026-12-06T15:49:54\u{2212}02:00",
            Some((1796579394, 0)),
            Some((1796579394, 0)),
        ),
        ("2026-12-06T15:49:54+0700", None, Some((1796546994, 0))),
        ("2026-12-06T15:49:54+07 00", None, Some((1796546994, 0))),
        ("2026-12-06T15:49:54+07", None, None),
        ("2026-12-06T15:49:54+07:60", None, None),
        (
            "2026-12-06T15:49:54+23:59",
            Some((1796485854, 0)),
            Some((1796485854, 0)),
        ),
        ("2026-12-06T15:49:54+24:00", None, None),
        ("2026-12-06T15:49:54 +07:00", None, Some((1796546994, 0))),
        ("2026-12-06T15:49:54 UTC", None, Some((1796572194, 0))),
        ("2026-12-06T15:49:54utc", None, Some((1796572194, 0))),
        (" 2026-12-06T15:49:54Z ", None, Some((1796572194, 0))),
        ("2026-12-06T15:49:54", None, None),
        ("2026-12-06T15:49:54Zx", None, None),
        ("2026-02-29T00:00:00Z", None, None),
        (
            "2024-02-29T00:00:00Z",
            Some((1709164800, 0)),
            Some((1709164800, 0)),
        ),
        ("2026-13-01T00:00:00Z", None, None),
        ("2026-12-06T24:00:00Z", None, None),
        ("2026-12-06T23:60:00Z", None, None),
        (
            "0000-01-01T00:00:00Z",
            Some((-62167219200, 0)),
            Some((-62167219200, 0)),
        ),
        ("2026-12-06", None, None),
        ("", None, None),
        ("2026-12-06T15:49:54Z\u{e9}", None, None),
        ("2026-12-06T15:49:54+0\u{e9}:00", None, None),
    ];
    const DATES: &[(&str, &str, Option<&str>)] = &[
        ("2026-12-06", "%Y-%m-%d", Some("2026-12-06")),
        ("2026-1-6", "%Y-%m-%d", Some("2026-01-06")),
        (" 2026-12-06", "%Y-%m-%d", Some("2026-12-06")),
        ("2026-12-06 ", "%Y-%m-%d", None),
        ("2026-02-29", "%Y-%m-%d", None),
        ("2024-02-29", "%Y-%m-%d", Some("2024-02-29")),
        ("20261206", "%Y%m%d", Some("2026-12-06")),
        ("2026126", "%Y%m%d", Some("2026-12-06")),
        ("2026 1 6", "%Y%m%d", Some("2026-01-06")),
        ("06/12/2026", "%d/%m/%Y", Some("2026-12-06")),
        ("6/12/2026", "%d/%m/%Y", Some("2026-12-06")),
        ("06-12-2026", "%d-%m-%Y", Some("2026-12-06")),
        ("06-12-2026", "%d/%m/%Y", None),
        ("0000-01-01", "%Y-%m-%d", Some("0000-01-01")),
        ("2026-12-06x", "%Y-%m-%d", None),
        ("", "%Y-%m-%d", None),
        ("2026", "%\u{e9}", None),
        ("2026", "%", None),
    ];
    const DATE_SERDE: &[(&str, Option<&str>)] = &[
        ("2026-12-06", Some("2026-12-06")),
        (" 2026 - 12 - 06 ", Some("2026-12-06")),
        ("2026-1-6", Some("2026-01-06")),
        ("2026/12/06", None),
        ("x", None),
        ("0099-01-02", Some("0099-01-02")),
    ];
    const NAIVE: &[(&str, &str, Option<i64>)] = &[
        (
            "2026-12-06T15:49:54",
            "%Y-%m-%dT%H:%M:%S%.f",
            Some(1796572194),
        ),
        (
            "2026-12-06T15:49:54.123456",
            "%Y-%m-%dT%H:%M:%S%.f",
            Some(1796572194),
        ),
        (
            "2026-12-06 15:49:54.1",
            "%Y-%m-%d %H:%M:%S%.f",
            Some(1796572194),
        ),
        ("2026-12-06T15:49:54.", "%Y-%m-%dT%H:%M:%S%.f", None),
        ("2026-12-06T24:00:00", "%Y-%m-%dT%H:%M:%S", None),
        ("2026-12-06T15:49:54Z", "%Y-%m-%dT%H:%M:%S%.f", None),
        ("2026-12-06T15:49", "%Y-%m-%dT%H:%M", Some(1796572140)),
    ];
    const MILLIS: [(i64, u32, i64); 4] = [
        (1796572194, 123456789, 1796572194123),
        (-1, 999999999, -1),
        (-1, 1, -1000),
        (0, 0, 0),
    ];

    #[test]
    fn formats_like_chrono() {
        // chrono's text is the year's date-time, then a fraction that depends only on
        // the nanoseconds and the format, then the offset; check every combination.
        const BASE: &str = "2025-12-06T14:29:54";
        let fraction = |s: &'static str| &s[BASE.len()..s.len() - 1];
        for (secs, auto, plain) in YEARS {
            let date_time = auto.strip_suffix(".123Z").unwrap();
            assert_eq!(plain, format!("{date_time}+00:00"));
            for (nanos, f_secs, f_micros, f_auto) in FRACTIONS {
                let t = at(secs, nanos);
                for (format, expected) in [
                    (SecondsFormat::Secs, f_secs),
                    (SecondsFormat::Micros, f_micros),
                    (SecondsFormat::AutoSi, f_auto),
                ] {
                    let expected = format!("{date_time}{}", fraction(expected));
                    assert_eq!(t.to_rfc3339_opts(format, true), format!("{expected}Z"));
                    assert_eq!(
                        t.to_rfc3339_opts(format, false),
                        format!("{expected}+00:00")
                    );
                }
                let auto = format!("{date_time}{}Z", fraction(f_auto));
                assert_eq!(serde_json::to_string(&t).unwrap(), format!("\"{auto}\""));
                assert_eq!(format!("{t:?}"), auto);
                assert_eq!(t.to_rfc3339(), auto.replace('Z', "+00:00"));
                // shortcut on from_str: signed years do not parse back.
                if !auto.starts_with(['+', '-']) {
                    assert_eq!(
                        serde_json::from_str::<Timestamp>(&format!("\"{auto}\"")).unwrap(),
                        t
                    );
                }
            }
        }
        for (secs, nanos, digits, kept) in TRUNC {
            assert_eq!(at(secs, nanos).trunc_subsecs(digits), at(secs, kept));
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

    /// chrono 0.4 accepted these; we do not (see the shortcut on `from_str`).
    const ONLY_CHRONO_RELAXED: &[&str] = &[
        "2026-12-6T15:49:54Z",
        "2026-12-06T5:49:54Z",
        "2026-12-06T15:49:5Z",
        "2026 -12-06T15:49:54Z",
        "+12026-12-06T15:49:54Z",
        "2026-12-06T23:59:60Z",
    ];

    /// (unix seconds, nanoseconds), or `None` when parsing fails.
    type Instant = Option<(i64, u32)>;

    fn ours(t: Result<Timestamp, ParseError>) -> Instant {
        t.ok().map(|t| (t.timestamp(), t.nanosecond()))
    }

    #[test]
    fn parses_like_chrono() {
        for &(s, strict, relaxed) in PARSED {
            assert_eq!(ours(Timestamp::parse_rfc3339(s)), strict, "strict {s:?}");
            assert_eq!(ours(s.parse()), relaxed, "relaxed {s:?}");
            let json = serde_json::to_string(s).unwrap();
            assert_eq!(
                ours(serde_json::from_str::<Timestamp>(&json).map_err(|_| ParseError)),
                relaxed,
                "serde {s:?}"
            );
        }
        for s in ONLY_CHRONO_RELAXED {
            assert!(s.parse::<Timestamp>().is_err(), "{s:?}");
        }
    }

    #[test]
    fn dates_and_naive_times_parse_like_chrono() {
        for &(s, fmt, expected) in DATES {
            assert_eq!(
                CalendarDate::parse_from_str(s, fmt)
                    .ok()
                    .map(|d| d.to_string())
                    .as_deref(),
                expected,
                "{s:?} {fmt:?}"
            );
        }
        for &(s, expected) in DATE_SERDE {
            let json = serde_json::to_string(s).unwrap();
            let ours = serde_json::from_str::<CalendarDate>(&json).ok();
            assert_eq!(ours.map(|d| d.to_string()).as_deref(), expected, "{s:?}");
            assert_eq!(
                ours.map(|d| serde_json::to_string(&d).unwrap()),
                expected.map(|d| format!("\"{d}\""))
            );
        }
        for &(s, fmt, expected) in NAIVE {
            assert_eq!(
                Timestamp::parse_naive_utc(s, fmt)
                    .ok()
                    .map(Timestamp::timestamp),
                expected,
                "{s:?} {fmt:?}"
            );
        }
        assert_eq!(
            Timestamp::parse_naive_utc("2026-12-06T15:49:54.123456", "%Y-%m-%dT%H:%M:%S%.f")
                .map(Timestamp::nanosecond),
            Ok(123_456_000)
        );
        let t = Timestamp::from_ymd_hms_nano(2026, 12, 6, 15, 49, 54, 123_456_789).unwrap();
        assert_eq!(t.timestamp(), 1_796_572_194);
        assert_eq!(t.timestamp_subsec_micros(), 123_456);
        for (secs, nanos, millis) in MILLIS {
            assert_eq!(at(secs, nanos).timestamp_millis(), millis);
        }
        assert_eq!(
            Timestamp::from_timestamp(t.timestamp(), 123_456_789),
            Some(t)
        );
        assert_eq!(Timestamp::from_timestamp(0, 1_000_000_000), None);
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
