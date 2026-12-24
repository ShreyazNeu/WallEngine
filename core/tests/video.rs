use wallengine_core::video::{Decoder, restore};

#[test]
fn software_requires_explicit_permission() {
    assert_eq!(
        Decoder::check(Some("d3d11va"), false),
        Ok(Decoder::Hardware)
    );
    assert!(Decoder::check(None, false).is_err());
    assert!(Decoder::check(Some("no"), false).is_err());
    assert_eq!(Decoder::check(Some("no"), true), Ok(Decoder::Software));
}

#[test]
fn only_restore_owned_previews_with_existing_originals() {
    assert!(restore(Some("poster.jpg"), "poster.jpg", true));
    assert!(!restore(Some("new.jpg"), "poster.jpg", true));
    assert!(!restore(None, "poster.jpg", true));
    assert!(!restore(Some("poster.jpg"), "poster.jpg", false));
}

#[test]
fn sign_in_only_reclaims_an_owned_picture_with_an_original() {
    use wallengine_core::video::can_resume;
    for current in ["old", "next"] {
        assert!(can_resume(Some(current), "old", Some("next"), true));
        assert!(!can_resume(Some(current), "old", Some("next"), false));
    }
    assert!(!can_resume(Some("manual"), "old", Some("next"), true));
    assert!(!can_resume(None, "old", None, true));
}
