//! PPK camera positions: RTKLIB epochs (`gnss_ppk`) linearly interpolated at DJI
//! Timestamp.MRK exposure events, with the antenna-to-CMOS offset applied, or at
//! photo capture times shifted by an explicit clock offset. Positions stay in the
//! PPK solution frame (WGS 84 / ITRF ellipsoidal) and feed `georef` as priors.
use super::{
    geodesy::{ecef_to_geodetic, enu_axes, Height},
    georef::CameraPrior,
    gnss::Quality,
    gnss_ppk::{gps_time, Epoch},
    xmp::{PositionClass, PositionPrior, MIN_SIGMA_M},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    /// MRK events and photos differ in number.
    Count,
    /// Photo capture times disagree with the MRK event sequence.
    Order,
}
/// One exposure: GPST nanoseconds and the CMOS position relative to the antenna
/// phase centre (north, east, down) in metres, as DJI writes it in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub index: u32,
    pub time_ns: i64,
    pub offset_ned_m: [f64; 3],
}
pub fn parse_mrk(text: &str) -> Result<Vec<Event>, Error> {
    if text.len() > 16 << 20 {
        return Err(Error::Limit);
    }
    let mut out: Vec<Event> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let t: Vec<&str> = line.split_whitespace().collect();
        let index: u32 = t
            .first()
            .and_then(|v| v.parse().ok())
            .ok_or(Error::Invalid)?;
        let week = t
            .get(2)
            .and_then(|v| v.strip_prefix('[')?.strip_suffix(']')?.parse::<u32>().ok())
            .ok_or(Error::Invalid)?;
        let time_ns =
            gps_time(week, t.get(1).ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
        let axis = |s: &str| {
            t.iter()
                .find_map(|v| v.strip_suffix(s)?.parse::<f64>().ok())
                .filter(|v| v.is_finite() && v.abs() < 10_000.)
                .map(|v| v / 1000.)
                .ok_or(Error::Invalid)
        };
        let offset_ned_m = [axis(",N")?, axis(",E")?, axis(",V")?];
        if out
            .last()
            .is_some_and(|e| e.index >= index || e.time_ns >= time_ns)
        {
            return Err(Error::Order);
        }
        if out.len() >= 100_000 {
            return Err(Error::Limit);
        }
        out.push(Event {
            index,
            time_ns,
            offset_ned_m,
        });
    }
    if out.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(out)
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    /// Largest spacing of the two bracketing epochs.
    pub max_gap_ns: i64,
    pub allow_float: bool,
}
/// Linear interpolation between the bracketing epochs, both usable and at most
/// `max_gap_ns` apart. Returns ECEF, per-axis east/north/up sigma and the class.
pub fn interpolate(
    epochs: &[Epoch],
    t: i64,
    p: Policy,
) -> Option<([f64; 3], [f64; 3], PositionClass)> {
    let i = epochs.partition_point(|e| e.time_ns <= t);
    let a = *epochs.get(i.checked_sub(1)?)?;
    let b = if a.time_ns == t { a } else { *epochs.get(i)? };
    if b.time_ns - a.time_ns > p.max_gap_ns {
        return None;
    }
    let class = match (a.quality, b.quality) {
        (Quality::Fixed, Quality::Fixed) => PositionClass::PpkFixed,
        (Quality::Fixed | Quality::Float, Quality::Fixed | Quality::Float) if p.allow_float => {
            PositionClass::PpkFloat
        }
        _ => return None,
    };
    let w = if b.time_ns == a.time_ns {
        0.
    } else {
        (t - a.time_ns) as f64 / (b.time_ns - a.time_ns) as f64
    };
    let x: [f64; 3] = std::array::from_fn(|k| a.ecef[k] + w * (b.ecef[k] - a.ecef[k]));
    let g = ecef_to_geodetic(x);
    let r = enu_axes(g[0], g[1]);
    let var = |e: &Epoch, k: usize| {
        (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| r[k][i] * e.covariance[i][j] * r[k][j])
                    .sum::<f64>()
            })
            .sum::<f64>()
    };
    let sigma = std::array::from_fn(|k| var(&a, k).max(var(&b, k)).sqrt().max(MIN_SIGMA_M));
    Some((x, sigma, class))
}
/// How exposure times are found.
#[derive(Debug, Clone, Copy)]
pub enum Timing<'a> {
    /// MRK events, assigned to photos in capture-time order.
    Mrk(&'a [Event]),
    /// GPST = photo capture time + offset (time zone, leap seconds, clock bias).
    PhotoTime { offset_ns: i64 },
}
/// Largest disagreement between photo-clock and MRK intervals when matching.
pub const MRK_TOLERANCE_NS: i64 = 1_500_000_000;
/// `photos` are (model image name, EXIF capture time). Returns priors and the
/// names left without a usable PPK position.
pub fn camera_priors(
    epochs: &[Epoch],
    photos: &[(String, Option<i64>)],
    timing: Timing,
    p: Policy,
) -> Result<(Vec<CameraPrior>, Vec<String>), Error> {
    if !(1..=60_000_000_000).contains(&p.max_gap_ns)
        || epochs.windows(2).any(|w| w[0].time_ns >= w[1].time_ns)
    {
        return Err(Error::Invalid);
    }
    let mut jobs: Vec<(&str, Option<(i64, [f64; 3])>)> = Vec::with_capacity(photos.len());
    match timing {
        Timing::PhotoTime { offset_ns } => {
            for (name, t) in photos {
                jobs.push((
                    name.as_str(),
                    t.and_then(|t| t.checked_add(offset_ns))
                        .map(|t| (t, [0.; 3])),
                ));
            }
        }
        Timing::Mrk(events) => {
            if events.len() != photos.len() {
                return Err(Error::Count);
            }
            let mut order: Vec<(i64, &str)> = photos
                .iter()
                .map(|(n, t)| t.map(|t| (t, n.as_str())).ok_or(Error::Order))
                .collect::<Result<_, _>>()?;
            order.sort();
            let mut d: Vec<i64> = order
                .iter()
                .zip(events)
                .map(|(o, e)| e.time_ns - o.0)
                .collect();
            d.sort_unstable();
            let median = d[d.len() / 2];
            if d.iter().any(|v| (v - median).abs() > MRK_TOLERANCE_NS) {
                return Err(Error::Order);
            }
            jobs.extend(
                order
                    .iter()
                    .zip(events)
                    .map(|(o, e)| (o.1, Some((e.time_ns, e.offset_ned_m)))),
            );
        }
    }
    let (mut priors, mut missing) = (Vec::new(), Vec::new());
    for (name, job) in jobs {
        let Some((x, sigma_m, class, off)) =
            job.and_then(|(t, off)| interpolate(epochs, t, p).map(|(x, s, c)| (x, s, c, off)))
        else {
            missing.push(name.to_owned());
            continue;
        };
        let g = ecef_to_geodetic(x);
        let r = enu_axes(g[0], g[1]);
        let enu = [off[1], off[0], -off[2]];
        let cam = std::array::from_fn(|i| x[i] + (0..3).map(|k| r[k][i] * enu[k]).sum::<f64>());
        let [lon, lat, h] = ecef_to_geodetic(cam);
        priors.push(CameraPrior {
            name: name.to_owned(),
            prior: PositionPrior {
                lon,
                lat,
                altitude_m: Some(h),
                sigma_m,
                class,
            },
            height: Height::Ellipsoidal,
        });
    }
    Ok((priors, missing))
}
#[cfg(test)]
mod tests {
    use super::super::geodesy::{Crs, Datum, Frame};
    use super::*;
    const S: i64 = 1_000_000_000;
    fn frame() -> Frame {
        Frame {
            datum: Datum::Wgs84,
            height: Height::Ellipsoidal,
            origin: [105.8, 21.0, 20.],
        }
    }
    /// Straight flight at 10 m/s east, 3 m/s north, climbing 0.2 m/s; RTKLIB at 5 Hz.
    fn track(t_ns: i64) -> [f64; 3] {
        let t = t_ns as f64 / 1e9;
        [10. * t, 3. * t, 120. + 0.2 * t]
    }
    const T0: i64 = 2048 * 604_800 * S + 3600 * S;
    fn epochs() -> Vec<Epoch> {
        (0..300)
            .map(|i| Epoch {
                time_ns: T0 + i * S / 5,
                ecef: frame().local_to_ecef(track(i * S / 5)),
                covariance: [[1e-4, 0., 0.], [0., 1e-4, 0.], [0., 0., 1e-4]],
                quality: Quality::Fixed,
                satellites: 14,
                age_s: 0.5,
                ratio: 20.,
            })
            .collect()
    }
    fn policy() -> Policy {
        Policy {
            max_gap_ns: S / 2,
            allow_float: false,
        }
    }
    fn local(c: &CameraPrior) -> [f64; 3] {
        let p = c.prior;
        frame()
            .to_local(
                Crs {
                    epsg: 4326,
                    height: Height::Ellipsoidal,
                },
                [p.lon, p.lat, p.altitude_m.unwrap()],
                None,
            )
            .unwrap()
            .0
    }
    #[test]
    fn mrk_events_interpolate_with_lever_arm() {
        // Two DJI lines in the field layout; then a synthetic event every 2.1 s.
        let head = "1\t443267.553847\t[2133]\t   -12,N\t    10,E\t   174,V\t21.03117633,Lat\t105.77938498,Lon\t54.296,Ellh\t0.012, 0.010, 0.025\t50,Q\n\
                    2\t443269.554000\t[2133]\t   -11,N\t     9,E\t   175,V\t21.03,Lat\t105.77,Lon\t54.2,Ellh\t0.012, 0.010, 0.025\t50,Q\n";
        let e = parse_mrk(head).unwrap();
        assert_eq!(e[0].offset_ned_m, [-0.012, 0.010, 0.174]);
        assert_eq!(e[1].time_ns - e[0].time_ns, 2_000_153_000);
        assert_eq!(
            parse_mrk(&head.replace("[2133]", "2133")),
            Err(Error::Invalid)
        );
        let events: Vec<Event> = (0..25)
            .map(|k| Event {
                index: k + 1,
                time_ns: T0 + 370_000_000 + i64::from(k) * 2_100_000_000,
                offset_ned_m: [0.012, -0.010, 0.174],
            })
            .collect();
        // EXIF clock: local time UTC+7, whole seconds, names not in capture order.
        let photos: Vec<(String, Option<i64>)> = events
            .iter()
            .enumerate()
            .rev()
            .map(|(k, e)| {
                (
                    format!("image_{:06}.jpg", (k * 7) % 25 + 1),
                    Some((e.time_ns + 7 * 3600 * S - 18 * S) / S * S),
                )
            })
            .collect();
        let (priors, missing) =
            camera_priors(&epochs(), &photos, Timing::Mrk(&events), policy()).unwrap();
        assert!(missing.is_empty());
        let by_time = |n: &str| {
            photos
                .iter()
                .position(|p| p.0 == n)
                .map(|i| 24 - i)
                .unwrap()
        };
        let mut worst: f64 = 0.;
        for c in &priors {
            let e = events[by_time(&c.name)];
            let want = track(e.time_ns - T0);
            let want = [want[0] - 0.010, want[1] + 0.012, want[2] - 0.174];
            let got = local(c);
            worst = worst.max((0..3).map(|i| (got[i] - want[i]).abs()).fold(0., f64::max));
            assert_eq!(c.prior.class, PositionClass::PpkFixed);
            assert!((c.prior.sigma_m[0] - 0.01).abs() < 1e-9);
        }
        eprintln!("SC-005 worst MRK camera error {:.6} m", worst);
        assert!(worst <= 0.001, "{worst}");
        assert_eq!(
            camera_priors(&epochs(), &photos[1..], Timing::Mrk(&events), policy()).err(),
            Some(Error::Count)
        );
        let mut shifted = photos.clone();
        shifted[3].1 = shifted[3].1.map(|t| t + 5 * S);
        assert_eq!(
            camera_priors(&epochs(), &shifted, Timing::Mrk(&events), policy()).err(),
            Some(Error::Order)
        );
    }
    #[test]
    fn photo_time_offset_gaps_and_quality() {
        let mut ep = epochs();
        // 2 s gap around t = 20.4 s; float epochs around t = 30.1 s.
        ep.retain(|e| !(T0 + 19 * S + S / 2..T0 + 21 * S).contains(&e.time_ns));
        ep.iter_mut()
            .filter(|e| (T0 + 30 * S..=T0 + 30 * S + S / 5).contains(&e.time_ns))
            .for_each(|e| e.quality = Quality::Float);
        let offset = -7 * 3600 * S + 18 * S;
        let photos: Vec<(String, Option<i64>)> = [5.3, 20.4, 30.1, 45.0, 70.0]
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("p{i}.jpg"), Some(T0 + (t * 1e9) as i64 - offset)))
            .chain([("no-time.jpg".to_owned(), None)])
            .collect();
        let (priors, missing) = camera_priors(
            &ep,
            &photos,
            Timing::PhotoTime { offset_ns: offset },
            policy(),
        )
        .unwrap();
        // 70 s is past the last epoch (59.8 s).
        assert_eq!(missing, ["p1.jpg", "p2.jpg", "p4.jpg", "no-time.jpg"]);
        for c in &priors {
            let t = [5.3, 20.4, 30.1, 45.0][c.name[1..2].parse::<usize>().unwrap()];
            let want = track((t * 1e9) as i64);
            let got = local(c);
            assert!(
                (0..3).all(|i| (got[i] - want[i]).abs() <= 0.001),
                "{got:?} {want:?}"
            );
        }
        let float = Policy {
            allow_float: true,
            ..policy()
        };
        let (priors, _) =
            camera_priors(&ep, &photos, Timing::PhotoTime { offset_ns: offset }, float).unwrap();
        assert!(priors
            .iter()
            .any(|c| c.name == "p2.jpg" && c.prior.class == PositionClass::PpkFloat));
        assert_eq!(
            camera_priors(
                &ep,
                &photos,
                Timing::PhotoTime { offset_ns: offset },
                Policy {
                    max_gap_ns: 0,
                    ..policy()
                }
            )
            .err(),
            Some(Error::Invalid)
        );
    }
}
