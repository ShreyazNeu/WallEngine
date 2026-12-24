use wallengine_core::layout::{Fit, Monitor, Rect, changes};

#[test]
fn changes_follow_identity_instead_of_enumeration_order() {
    let left = Monitor {
        id: "external".into(),
        bounds: Rect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        },
        dpi: 96,
    };
    let laptop = Monitor {
        id: "panel".into(),
        bounds: Rect {
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
        },
        dpi: 192,
    };
    let old = [left.clone(), laptop.clone()];
    assert!(changes(&old, &[laptop.clone(), left.clone()]).is_empty());
    let scaled = Monitor {
        dpi: 144,
        ..laptop.clone()
    };
    assert_eq!(changes(&old, &[scaled]), ["external", "panel"]);
    let portrait = Monitor {
        bounds: Rect {
            x: 0,
            y: 0,
            width: 1440,
            height: 2560,
        },
        ..laptop.clone()
    };
    assert_eq!(changes(&old, &[left, portrait]), ["panel"]);
    assert_eq!(changes(&[], &[laptop]), ["panel"]);
}

#[test]
fn odd_sizes_and_invalid_geometry() {
    let area = Rect {
        x: 0,
        y: 0,
        width: 101,
        height: 80,
    };
    assert_eq!(
        area.place(1, 1, Fit::Fit),
        Some(Rect {
            x: 10,
            width: 80,
            ..area
        })
    );
    assert_eq!(
        area.place(1, 1, Fit::Fill),
        Some(Rect {
            y: -11,
            height: 101,
            ..area
        })
    );
    assert_eq!(area.place(0, 1, Fit::Stretch), None);
    assert_eq!(Rect { height: 0, ..area }.place(1, 1, Fit::Center), None);
    assert_eq!(area.place(i32::MAX, 1, Fit::Fill), None);
}

#[test]
fn widescreen_source_on_portrait_display() {
    let area = Rect {
        x: -1080,
        y: -100,
        width: 1080,
        height: 1920,
    };
    let place = |mode| area.place(1920, 1080, mode).unwrap();
    assert_eq!(place(Fit::Stretch), area);
    assert_eq!(
        place(Fit::Fit),
        Rect {
            x: -1080,
            y: 556,
            width: 1080,
            height: 608
        }
    );
    assert_eq!(
        place(Fit::Fill),
        Rect {
            x: -2247,
            y: -100,
            width: 3413,
            height: 1920
        }
    );
    assert_eq!(
        place(Fit::Center),
        Rect {
            x: -1500,
            y: 320,
            width: 1920,
            height: 1080
        }
    );
}
