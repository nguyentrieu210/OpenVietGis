//! SPEC 101 SC-009 / FR-012. CI copies this file into a checkout of the release before SPEC 101
//! (53b6f421) and runs it there, against a VN-2000 layer file written by the current build.
//! That release must refuse the file with UNSUPPORTED_DATABASE and leave it byte for byte unchanged.
use ovg_local_storage::{Error, LocalStore};

#[test]
fn previous_release_refuses_a_vn2000_layer_file() {
    let path = std::path::PathBuf::from(std::env::var("OVG_SC009_FIXTURE").expect("OVG_SC009_FIXTURE"));
    let before = std::fs::read(&path).unwrap();
    let err = LocalStore::open(&path, 32 * 1024 * 1024)
        .err()
        .expect("the release before SPEC 101 must refuse a VN-2000 layer file");
    assert!(matches!(err, Error::Unsupported), "{err}");
    assert_eq!(err.to_string(), "UNSUPPORTED_DATABASE");
    assert_eq!(std::fs::read(&path).unwrap(), before, "the refused file must not change");
}
