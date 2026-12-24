use wallengine_core::start;

#[test]
fn older_windows_never_reaches_desktop_access() {
    assert!(start(Some(26099), || panic!("desktop accessed")).is_err());
}

#[test]
fn unknown_build_fails_closed_with_a_distinct_message() {
    assert_eq!(
        start(None, || panic!("desktop accessed")),
        Err("WallEngine could not verify the Windows build.")
    );
}

#[test]
fn threshold_and_local_build_run_the_desktop_entry_point() {
    for build in [26100, 26300] {
        assert_eq!(start(Some(build), || build), Ok(build));
    }
}
