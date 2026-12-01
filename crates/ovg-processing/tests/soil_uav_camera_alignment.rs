use ovg_processing::photogrammetry::{alignment3d, survey::Control};

// Camera positions measured by onboard GNSS/IMU in the dataset's local metric frame.
// The four held-out cameras share the flight and sensor with the sixteen fit cameras.
#[test]
fn held_out_camera_centres_agree_with_independent_svd() {
    let centres = include_str!(
        "../../../specs/076-tile-native-photogrammetry/evidence/soil-uav-20-camera-centres.csv"
    );
    let (mut fit, mut held_out) = (Vec::new(), Vec::new());
    for (index, row) in centres.lines().skip(1).enumerate() {
        let fields: Vec<_> = row.split(',').collect();
        assert_eq!(fields.len(), 8);
        assert_eq!(fields[0], format!("04_A_DSC{:05}.JPG", 128 + index));
        let point =
            |start: usize| std::array::from_fn(|i| fields[start + i].parse::<f64>().unwrap());
        let camera = Control {
            local: point(2),
            target: point(5),
            weight: 1.0,
        };
        if (index + 1) % 5 == 0 {
            assert_eq!(fields[1], "check");
            held_out.push(camera);
        } else {
            assert_eq!(fields[1], "fit");
            fit.push(camera);
        }
    }
    assert_eq!((fit.len(), held_out.len()), (16, 4));
    let transform = alignment3d::fit(&fit).unwrap();
    let check = alignment3d::check(transform, &held_out).unwrap();
    assert_eq!(check.count, 4);
    // Numerical agreement with the SVD reference, in metres, for this exact fixture.
    // These are repeatability checks, not survey accuracy thresholds.
    for (observed, reference) in [
        (check.xy_rmse, 3.3316857958583075),
        (check.z_rmse, 2.01713098227777),
        (check.max_3d, 6.802609168985164),
    ] {
        assert!(
            (observed - reference).abs() < 1e-7,
            "{observed} vs {reference}"
        );
    }
}
