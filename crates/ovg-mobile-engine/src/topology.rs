//! SPEC 095 topology check on one layer, pure `geo`: the processing tool `topology_check` and
//! Desktop call it directly. Same rules as the Web SQL in `ovg_storage::processing_jobs`.
use crate::processing::combined;
use crate::Error;
use geo::{
    Area, BooleanOps, BoundingRect, Centroid, Geometry, Intersects, MultiPolygon, Point, Polygon,
    Relate, Validation,
};

/// One error. `kind` is `invalid` (envelope centre), `overlap` (interiors share area; centroid
/// of the shared part), `gap` (hole of the union of the layer; its centroid) or `dangle` (open
/// line end touching no other feature). `feature`/`other` index the input; `other` > `feature`
/// by id byte order.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub kind: &'static str,
    pub feature: Option<usize>,
    pub other: Option<usize>,
    pub location: Point<f64>,
    pub area: Option<f64>,
}

/// Checks a single-family layer. Invalid polygons are reported and left out of the overlap and
/// gap checks, which need valid input.
pub fn check(
    ids: &[&str],
    geometries: &[Geometry<f64>],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Issue>, Error> {
    let mut issues = Vec::new();
    let mut polygons: Vec<(usize, MultiPolygon<f64>)> = Vec::new();
    for (i, g) in geometries.iter().enumerate() {
        if !g.is_valid() {
            let centre = g.bounding_rect().ok_or(Error::InvalidBatch)?.center();
            issues.push(Issue {
                kind: "invalid",
                feature: Some(i),
                other: None,
                location: centre.into(),
                area: None,
            });
        } else if let Geometry::Polygon(p) = g {
            polygons.push((i, MultiPolygon(vec![p.clone()])));
        }
    }
    for (i, a) in &polygons {
        for (j, b) in &polygons {
            if cancel() {
                return Err(Error::Cancelled);
            }
            if ids[*i] >= ids[*j]
                || !geometries[*i]
                    .relate(&geometries[*j])
                    .matches("2********")
                    .unwrap_or(false)
            {
                continue;
            }
            let shared = a.intersection(b);
            if let Some(location) = shared.centroid() {
                issues.push(Issue {
                    kind: "overlap",
                    feature: Some(*i),
                    other: Some(*j),
                    location,
                    area: Some(shared.unsigned_area()),
                });
            }
        }
    }
    let all: Vec<Geometry<f64>> = polygons
        .iter()
        .map(|(i, _)| geometries[*i].clone())
        .collect();
    for part in combined(&all, &|| cancel())?.0 {
        for ring in part.interiors() {
            let hole = Polygon::new(ring.clone(), vec![]);
            if let Some(location) = hole.centroid() {
                issues.push(Issue {
                    kind: "gap",
                    feature: None,
                    other: None,
                    location,
                    area: Some(hole.unsigned_area()),
                });
            }
        }
    }
    for (i, g) in geometries.iter().enumerate() {
        let Geometry::LineString(line) = g else {
            continue;
        };
        if line.is_closed() {
            continue;
        }
        for end in [line.0.first(), line.0.last()].into_iter().flatten() {
            let end = Point::from(*end);
            if !geometries
                .iter()
                .enumerate()
                .any(|(j, h)| j != i && h.intersects(&end))
            {
                issues.push(Issue {
                    kind: "dangle",
                    feature: Some(i),
                    other: None,
                    location: end,
                    area: None,
                });
            }
        }
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::{line_string, polygon};

    #[test]
    fn finds_overlap_gap_dangle_and_invalid() {
        // Four squares around a 1 x 1 hole; "b" overlaps "a" by 1 x 1.
        let polygons = [
            polygon![(x: 0., y: 0.), (x: 3., y: 0.), (x: 3., y: 1.), (x: 0., y: 1.)],
            polygon![(x: 2., y: 0.), (x: 3., y: 0.), (x: 3., y: 3.), (x: 2., y: 3.)],
            polygon![(x: 0., y: 2.), (x: 3., y: 2.), (x: 3., y: 3.), (x: 0., y: 3.)],
            polygon![(x: 0., y: 0.), (x: 1., y: 0.), (x: 1., y: 3.), (x: 0., y: 3.)],
        ];
        let gs: Vec<Geometry<f64>> = polygons.into_iter().map(Geometry::Polygon).collect();
        let issues = check(&["a", "b", "c", "d"], &gs, &|| false).unwrap();
        let kinds: Vec<_> = issues
            .iter()
            .map(|i| (i.kind, i.feature, i.other, i.area))
            .collect();
        assert!(kinds.contains(&("overlap", Some(0), Some(1), Some(1.0))));
        assert!(kinds.contains(&("gap", None, None, Some(1.0))));
        let gap = issues.iter().find(|i| i.kind == "gap").unwrap();
        assert_eq!(gap.location, Point::new(1.5, 1.5));
        assert_eq!(issues.iter().filter(|i| i.kind == "overlap").count(), 4);

        let lines = [
            Geometry::LineString(line_string![(x: 0., y: 0.), (x: 2., y: 0.)]),
            Geometry::LineString(line_string![(x: 1., y: 0.), (x: 1., y: 2.)]),
        ];
        let dangles = check(&["l1", "l2"], &lines, &|| false).unwrap();
        let ends: Vec<_> = dangles.iter().map(|i| (i.feature, i.location)).collect();
        assert_eq!(
            ends,
            [
                (Some(0), Point::new(0., 0.)),
                (Some(0), Point::new(2., 0.)),
                (Some(1), Point::new(1., 2.))
            ]
        );

        let bowtie = Geometry::Polygon(
            polygon![(x: 0., y: 0.), (x: 2., y: 2.), (x: 2., y: 0.), (x: 0., y: 2.)],
        );
        let invalid = check(&["x"], &[bowtie], &|| false).unwrap();
        assert_eq!(invalid[0].kind, "invalid");
        assert_eq!(invalid[0].location, Point::new(1., 1.));
        assert!(matches!(
            check(&["a", "b"], &gs[..2], &|| true),
            Err(Error::Cancelled)
        ));
    }
}
