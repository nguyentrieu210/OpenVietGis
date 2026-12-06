//! XY simple features with GeoJSON, WKT and WKB codecs. Z and M ordinates are dropped.
use serde_json::{json, Value};

pub type Pos = [f64; 2];

#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    Point(Pos),
    MultiPoint(Vec<Pos>),
    LineString(Vec<Pos>),
    MultiLineString(Vec<Vec<Pos>>),
    Polygon(Vec<Vec<Pos>>),
    MultiPolygon(Vec<Vec<Vec<Pos>>>),
}

fn finite(p: Pos) -> Option<Pos> {
    (p[0].is_finite() && p[1].is_finite()).then_some(p)
}
fn ring_ok(r: &[Pos]) -> bool {
    r.len() >= 4 && r.first() == r.last()
}
fn polygon_ok(p: &[Vec<Pos>]) -> bool {
    !p.is_empty() && p.iter().all(|r| ring_ok(r))
}
/// Close an open ring; readers accept rings whose last vertex repeats implicitly.
pub(crate) fn close(mut ring: Vec<Pos>) -> Vec<Pos> {
    if ring.first() != ring.last() {
        if let Some(&first) = ring.first() {
            ring.push(first);
        }
    }
    ring
}

impl Geometry {
    /// Structural validity: non-empty parts, lines with two vertices, closed rings of four.
    pub fn checked(self) -> Option<Self> {
        let ok = match &self {
            Self::Point(_) => true,
            Self::MultiPoint(p) => !p.is_empty(),
            Self::LineString(l) => l.len() >= 2,
            Self::MultiLineString(m) => !m.is_empty() && m.iter().all(|l| l.len() >= 2),
            Self::Polygon(p) => polygon_ok(p),
            Self::MultiPolygon(m) => !m.is_empty() && m.iter().all(|p| polygon_ok(p)),
        };
        ok.then_some(self)
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Point(_) => "Point",
            Self::MultiPoint(_) => "MultiPoint",
            Self::LineString(_) => "LineString",
            Self::MultiLineString(_) => "MultiLineString",
            Self::Polygon(_) => "Polygon",
            Self::MultiPolygon(_) => "MultiPolygon",
        }
    }

    /// Every vertex path: points one each, lines whole, polygons ring by ring.
    pub fn paths(&self) -> Vec<&[Pos]> {
        match self {
            Self::Point(p) => vec![std::slice::from_ref(p)],
            Self::MultiPoint(p) => p.iter().map(std::slice::from_ref).collect(),
            Self::LineString(l) => vec![l],
            Self::MultiLineString(m) | Self::Polygon(m) => m.iter().map(Vec::as_slice).collect(),
            Self::MultiPolygon(m) => m.iter().flatten().map(Vec::as_slice).collect(),
        }
    }

    pub fn map(&self, f: &mut impl FnMut(Pos) -> Option<Pos>) -> Option<Self> {
        let mut seq = |s: &Vec<Pos>| s.iter().map(|p| f(*p)).collect::<Option<Vec<_>>>();
        Some(match self {
            Self::Point(p) => Self::Point(seq(&vec![*p])?[0]),
            Self::MultiPoint(p) => Self::MultiPoint(seq(p)?),
            Self::LineString(l) => Self::LineString(seq(l)?),
            Self::MultiLineString(m) => {
                Self::MultiLineString(m.iter().map(&mut seq).collect::<Option<_>>()?)
            }
            Self::Polygon(m) => Self::Polygon(m.iter().map(&mut seq).collect::<Option<_>>()?),
            Self::MultiPolygon(m) => Self::MultiPolygon(
                m.iter()
                    .map(|p| p.iter().map(&mut seq).collect::<Option<_>>())
                    .collect::<Option<_>>()?,
            ),
        })
    }

    pub fn from_geojson(v: &Value) -> Option<Self> {
        fn pos(v: &Value) -> Option<Pos> {
            let a = v.as_array()?;
            (a.len() >= 2).then_some(())?;
            finite([a[0].as_f64()?, a[1].as_f64()?])
        }
        fn seq(v: &Value) -> Option<Vec<Pos>> {
            v.as_array()?.iter().map(pos).collect()
        }
        fn seqs(v: &Value) -> Option<Vec<Vec<Pos>>> {
            v.as_array()?.iter().map(seq).collect()
        }
        let c = &v["coordinates"];
        match v["type"].as_str()? {
            "Point" => Self::Point(pos(c)?),
            "MultiPoint" => Self::MultiPoint(seq(c)?),
            "LineString" => Self::LineString(seq(c)?),
            "MultiLineString" => Self::MultiLineString(seqs(c)?),
            "Polygon" => Self::Polygon(seqs(c)?),
            "MultiPolygon" => {
                Self::MultiPolygon(c.as_array()?.iter().map(seqs).collect::<Option<_>>()?)
            }
            _ => return None,
        }
        .checked()
    }

    pub fn to_geojson(&self) -> Value {
        let c = match self {
            Self::Point(p) => json!(p),
            Self::MultiPoint(p) | Self::LineString(p) => json!(p),
            Self::MultiLineString(m) | Self::Polygon(m) => json!(m),
            Self::MultiPolygon(m) => json!(m),
        };
        json!({"type": self.kind(), "coordinates": c})
    }

    pub fn to_wkt(&self) -> String {
        fn seq(p: &[Pos]) -> String {
            let v: Vec<String> = p.iter().map(|p| format!("{} {}", p[0], p[1])).collect();
            format!("({})", v.join(", "))
        }
        fn seqs(m: &[Vec<Pos>]) -> String {
            let v: Vec<String> = m.iter().map(|s| seq(s)).collect();
            format!("({})", v.join(", "))
        }
        let body = match self {
            Self::Point(p) => seq(std::slice::from_ref(p)),
            Self::MultiPoint(p) => {
                let v: Vec<String> = p.iter().map(|p| seq(std::slice::from_ref(p))).collect();
                format!("({})", v.join(", "))
            }
            Self::LineString(l) => seq(l),
            Self::MultiLineString(m) | Self::Polygon(m) => seqs(m),
            Self::MultiPolygon(m) => {
                let v: Vec<String> = m.iter().map(|p| seqs(p)).collect();
                format!("({})", v.join(", "))
            }
        };
        format!("{} {body}", self.kind().to_ascii_uppercase())
    }

    /// Bounded WKT reader for the six simple types. Z, M and ZM ordinates are ignored.
    pub fn from_wkt(text: &str) -> Option<Self> {
        let mut c = Cursor {
            s: text.as_bytes(),
            i: 0,
        };
        let word = c.word().to_ascii_uppercase();
        // QGIS writes `PointZ (...)`: the dimension tag may be attached to the type name.
        let kind = ["ZM", "Z", "M"]
            .iter()
            .find_map(|t| word.strip_suffix(t))
            .unwrap_or(&word);
        let tag = c.word().to_ascii_uppercase();
        let attached = kind.len() < word.len();
        if !matches!(tag.as_str(), "" | "Z" | "M" | "ZM") || (attached && !tag.is_empty()) {
            return None;
        }
        let g = match kind {
            "POINT" => {
                let p = c.seq()?;
                (p.len() == 1).then_some(())?;
                Self::Point(p[0])
            }
            "MULTIPOINT" => Self::MultiPoint(c.multipoint()?),
            "LINESTRING" => Self::LineString(c.seq()?),
            "MULTILINESTRING" => Self::MultiLineString(c.list(Cursor::seq)?),
            "POLYGON" => Self::Polygon(c.list(Cursor::seq)?.into_iter().map(close).collect()),
            "MULTIPOLYGON" => Self::MultiPolygon(
                c.list(|c| c.list(Cursor::seq))?
                    .into_iter()
                    .map(|p| p.into_iter().map(close).collect())
                    .collect(),
            ),
            _ => return None,
        };
        c.ws();
        (c.i == c.s.len()).then_some(())?;
        g.checked()
    }

    pub fn to_wkb(&self) -> Vec<u8> {
        let mut o = Vec::new();
        self.put_wkb(&mut o);
        o
    }
    fn put_wkb(&self, o: &mut Vec<u8>) {
        fn n(o: &mut Vec<u8>, v: usize) {
            o.extend((v as u32).to_le_bytes());
        }
        fn seq(o: &mut Vec<u8>, p: &[Pos]) {
            n(o, p.len());
            for p in p {
                o.extend(p[0].to_le_bytes());
                o.extend(p[1].to_le_bytes());
            }
        }
        fn rings(o: &mut Vec<u8>, m: &[Vec<Pos>]) {
            n(o, m.len());
            m.iter().for_each(|r| seq(o, r));
        }
        let code: u32 = match self {
            Self::Point(_) => 1,
            Self::LineString(_) => 2,
            Self::Polygon(_) => 3,
            Self::MultiPoint(_) => 4,
            Self::MultiLineString(_) => 5,
            Self::MultiPolygon(_) => 6,
        };
        o.push(1);
        o.extend(code.to_le_bytes());
        match self {
            Self::Point(p) => {
                o.extend(p[0].to_le_bytes());
                o.extend(p[1].to_le_bytes());
            }
            Self::LineString(l) => seq(o, l),
            Self::Polygon(r) => rings(o, r),
            Self::MultiPoint(p) => {
                n(o, p.len());
                p.iter().for_each(|p| Self::Point(*p).put_wkb(o));
            }
            Self::MultiLineString(m) => {
                n(o, m.len());
                m.iter().for_each(|l| seq_geom(o, 2, l));
            }
            Self::MultiPolygon(m) => {
                n(o, m.len());
                for p in m {
                    o.push(1);
                    o.extend(3u32.to_le_bytes());
                    rings(o, p);
                }
            }
        }
        fn seq_geom(o: &mut Vec<u8>, code: u32, p: &[Pos]) {
            o.push(1);
            o.extend(code.to_le_bytes());
            seq(o, p);
        }
    }

    /// OGC WKB or EWKB, either byte order, 2D/Z/M/ZM. Collections are refused.
    pub fn from_wkb(bytes: &[u8]) -> Option<Self> {
        let mut r = Wkb {
            b: bytes,
            i: 0,
            le: true,
        };
        let g = r.geom(None)?;
        (r.i == bytes.len()).then_some(())?;
        g.checked()
    }
}

struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
}
impl<'a> Cursor<'a> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        let hit = self.s.get(self.i) == Some(&c);
        self.i += usize::from(hit);
        hit
    }
    fn word(&mut self) -> &'a str {
        self.ws();
        let start = self.i;
        while self.s.get(self.i).is_some_and(u8::is_ascii_alphabetic) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).unwrap_or("")
    }
    fn number(&mut self) -> Option<f64> {
        self.ws();
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
        {
            self.i += 1;
        }
        let v: f64 = std::str::from_utf8(&self.s[start..self.i])
            .ok()?
            .parse()
            .ok()?;
        v.is_finite().then_some(v)
    }
    fn pos(&mut self) -> Option<Pos> {
        let p = [self.number()?, self.number()?];
        for _ in 0..2 {
            self.ws();
            if self
                .s
                .get(self.i)
                .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
            {
                self.number()?;
            }
        }
        Some(p)
    }
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        self.eat(b'(').then_some(())?;
        let mut out = vec![item(self)?];
        while self.eat(b',') {
            out.push(item(self)?);
        }
        self.eat(b')').then_some(out)
    }
    fn seq(&mut self) -> Option<Vec<Pos>> {
        self.list(Self::pos)
    }
    fn multipoint(&mut self) -> Option<Vec<Pos>> {
        self.list(|c| {
            if c.eat(b'(') {
                let p = c.pos()?;
                c.eat(b')').then_some(p)
            } else {
                c.pos()
            }
        })
    }
}

struct Wkb<'a> {
    b: &'a [u8],
    i: usize,
    le: bool,
}
impl Wkb<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let v: [u8; N] = self
            .b
            .get(self.i..self.i.checked_add(N)?)?
            .try_into()
            .ok()?;
        self.i += N;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        let v = self.take::<4>()?;
        Some(if self.le {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        })
    }
    fn f64(&mut self) -> Option<f64> {
        let v = self.take::<8>()?;
        Some(if self.le {
            f64::from_le_bytes(v)
        } else {
            f64::from_be_bytes(v)
        })
    }
    /// Count of items that each need at least `size` more bytes.
    fn count(&mut self, size: usize) -> Option<usize> {
        let n = self.u32()? as usize;
        (n <= (self.b.len() - self.i) / size).then_some(n)
    }
    fn pos(&mut self, dims: usize) -> Option<Pos> {
        let p = [self.f64()?, self.f64()?];
        for _ in 2..dims {
            self.f64()?;
        }
        finite(p)
    }
    fn seq(&mut self, dims: usize) -> Option<Vec<Pos>> {
        let n = self.count(8 * dims)?;
        (0..n).map(|_| self.pos(dims)).collect()
    }
    fn rings(&mut self, dims: usize) -> Option<Vec<Vec<Pos>>> {
        let n = self.count(4)?;
        (0..n).map(|_| self.seq(dims)).collect()
    }
    fn geom(&mut self, want: Option<u32>) -> Option<Geometry> {
        self.le = match self.take::<1>()?[0] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let raw = self.u32()?;
        if raw & 0x2000_0000 != 0 {
            self.u32()?; // EWKB SRID
        }
        let (z, m) = (raw & 0x8000_0000 != 0, raw & 0x4000_0000 != 0);
        let code = raw & 0x0FFF_FFFF;
        let (kind, iso) = (code % 1000, code / 1000);
        if iso > 3 || want.is_some_and(|w| w != kind) {
            return None;
        }
        let dims =
            2 + usize::from(z || iso == 1 || iso == 3) + usize::from(m || iso == 2 || iso == 3);
        Some(match kind {
            1 => Geometry::Point(self.pos(dims)?),
            2 => Geometry::LineString(self.seq(dims)?),
            3 => Geometry::Polygon(self.rings(dims)?),
            4..=6 => {
                // Parts must be the matching simple type, so nesting stops here.
                let n = self.count(9)?;
                let parts = (0..n)
                    .map(|_| self.geom(Some(kind - 3)))
                    .collect::<Option<Vec<_>>>()?;
                let mut points = Vec::new();
                let mut paths = Vec::new();
                let mut polygons = Vec::new();
                for part in parts {
                    match part {
                        Geometry::Point(p) => points.push(p),
                        Geometry::LineString(l) => paths.push(l),
                        Geometry::Polygon(p) => polygons.push(p),
                        _ => return None,
                    }
                }
                match kind {
                    4 => Geometry::MultiPoint(points),
                    5 => Geometry::MultiLineString(paths),
                    _ => Geometry::MultiPolygon(polygons),
                }
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wkt_and_wkb_round_trip_every_type() {
        for wkt in [
            "POINT (1 2)",
            "MULTIPOINT ((1 2), (3 4))",
            "LINESTRING (0 0, 1.5 -2)",
            "MULTILINESTRING ((0 0, 1 1), (2 2, 3 3))",
            "POLYGON ((0 0, 4 0, 4 4, 0 0), (1 1, 2 1, 2 2, 1 1))",
            "MULTIPOLYGON (((0 0, 1 0, 1 1, 0 0)), ((5 5, 6 5, 6 6, 5 5)))",
        ] {
            let g = Geometry::from_wkt(wkt).unwrap();
            assert_eq!(g.to_wkt(), wkt);
            assert_eq!(Geometry::from_wkb(&g.to_wkb()), Some(g.clone()));
            assert_eq!(Geometry::from_geojson(&g.to_geojson()), Some(g));
        }
    }

    #[test]
    fn readers_accept_common_variants_and_refuse_garbage() {
        assert_eq!(
            Geometry::from_wkt(" point z (1 2 3) "),
            Some(Geometry::Point([1.0, 2.0]))
        );
        assert_eq!(
            Geometry::from_wkt("PointZ (1 2 3)"),
            Some(Geometry::Point([1.0, 2.0]))
        );
        assert_eq!(
            Geometry::from_wkt("MultiPointZM ((1 2 3 4), (3 4 5 6))"),
            Geometry::from_wkt("MULTIPOINT (1 2, 3 4)")
        );
        assert_eq!(
            Geometry::from_wkt("MULTIPOINT (1 2, 3 4)"),
            Some(Geometry::MultiPoint(vec![[1.0, 2.0], [3.0, 4.0]]))
        );
        assert_eq!(
            Geometry::from_wkt("POLYGON((0 0,1 0,1 1))")
                .unwrap()
                .to_wkt(),
            "POLYGON ((0 0, 1 0, 1 1, 0 0))"
        );
        for bad in [
            "",
            "POINT EMPTY",
            "POINT (1)",
            "POINT (1 2",
            "GEOMETRYCOLLECTION (POINT (1 2))",
            "LINESTRING (1 1)",
            "POINT (nan 1)",
            "POINTZ Z (1 2 3)",
        ] {
            assert_eq!(Geometry::from_wkt(bad), None, "{bad}");
        }
        // Big-endian ISO PointZ, EWKB with SRID, and a hostile point count.
        let mut be = vec![0, 0, 0, 0x03, 0xe9];
        for v in [1.0f64, 2.0, 3.0] {
            be.extend(v.to_be_bytes());
        }
        assert_eq!(Geometry::from_wkb(&be), Some(Geometry::Point([1.0, 2.0])));
        let mut ewkb = vec![1];
        ewkb.extend(0x2000_0001u32.to_le_bytes());
        ewkb.extend(4326u32.to_le_bytes());
        ewkb.extend(1.0f64.to_le_bytes());
        ewkb.extend(2.0f64.to_le_bytes());
        assert_eq!(Geometry::from_wkb(&ewkb), Some(Geometry::Point([1.0, 2.0])));
        let mut huge = vec![1, 2, 0, 0, 0];
        huge.extend(u32::MAX.to_le_bytes());
        assert_eq!(Geometry::from_wkb(&huge), None);
        assert_eq!(Geometry::from_wkb(&[1, 7, 0, 0, 0, 0, 0, 0, 0]), None);
    }
}
