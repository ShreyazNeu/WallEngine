//! Decisions are evaluated on notifications and the earliest pending deadline.
use crate::layout::Rect;
use std::time::{Duration, Instant};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Global {
    pub manual: bool,
    pub locked: bool,
    pub sleeping: bool,
    pub display_off: bool,
    pub saver: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    Fullscreen,
    Maximized,
}
#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub bounds: Rect,
    pub maximized: bool,
}

fn contains(a: Rect, b: Rect) -> bool {
    a.x <= b.x
        && a.y <= b.y
        && i64::from(a.x) + i64::from(a.width) >= i64::from(b.x) + i64::from(b.width)
        && i64::from(a.y) + i64::from(a.height) >= i64::from(b.y) + i64::from(b.height)
}
pub fn coverage(screen: Rect, work: Rect, windows: &[Window]) -> Option<Cover> {
    let mut result = None;
    for w in windows {
        if w.maximized && contains(w.bounds, work) {
            result = Some(Cover::Maximized);
        } else if contains(w.bounds, screen) {
            return Some(Cover::Fullscreen);
        }
    }
    result
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    #[default]
    Active,
    Hidden(Instant),
    Deep,
}
const COVER_GRACE: Duration = Duration::from_secs(5);

impl State {
    /// Retain a ready decoder only during the bounded window-coverage grace period.
    pub fn hold_video(self, global: Global, cover: Option<Cover>) -> bool {
        matches!(self, Self::Hidden(_)) && global == Global::default() && cover.is_some()
    }

    pub fn update(self, global: Global, cover: Option<Cover>, now: Instant) -> Self {
        if global.sleeping || global.locked || global.display_off || global.saver {
            return Self::Deep;
        }
        if !global.manual && cover.is_none() {
            return Self::Active;
        }
        match self {
            Self::Active => Self::Hidden(now + COVER_GRACE),
            Self::Hidden(due) if due <= now => Self::Deep,
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_hold_ends_on_timeout_or_any_global_pause() {
        let now = Instant::now();
        let cover = Some(Cover::Maximized);
        let normal = Global::default();
        let hidden = State::Active.update(normal, cover, now);
        assert!(hidden.hold_video(normal, cover));
        assert!(!hidden.hold_video(
            Global {
                manual: true,
                ..normal
            },
            cover
        ));
        assert!(!hidden.hold_video(
            Global {
                locked: true,
                ..normal
            },
            cover
        ));
        assert!(
            !hidden
                .update(normal, cover, now + Duration::from_secs(5))
                .hold_video(normal, cover)
        );
        assert!(!hidden.update(normal, None, now).hold_video(normal, None));
    }

    #[test]
    fn cover_is_per_display_and_respects_work_area() {
        let screen = Rect {
            x: -2560,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let work = Rect {
            height: 1360,
            ..screen
        };
        let mut win = Window {
            bounds: work,
            maximized: false,
        };
        assert_eq!(coverage(screen, work, &[win]), None);
        win.maximized = true;
        assert_eq!(coverage(screen, work, &[win]), Some(Cover::Maximized));
        win.bounds = screen;
        assert_eq!(coverage(screen, work, &[win]), Some(Cover::Maximized));
        win.maximized = false;
        assert_eq!(coverage(screen, work, &[win]), Some(Cover::Fullscreen));
        let right = Rect { x: 0, ..screen };
        assert_eq!(coverage(right, right, &[win]), None);
    }
    #[test]
    fn deadlines_survive_overlap_and_stale_wakes() {
        let now = Instant::now();
        let g = Global::default();
        let covered = Some(Cover::Fullscreen);
        let a = State::Active.update(g, covered, now);
        let later = now + Duration::from_secs(4);
        assert_eq!(a.update(g, Some(Cover::Maximized), later), a);
        assert_eq!(
            a.update(g, covered, later + Duration::from_secs(1)),
            State::Deep
        );
        let b = a.update(g, None, later).update(g, covered, later);
        assert_eq!(b.update(g, covered, now + Duration::from_secs(5)), b);
    }
    #[test]
    fn hard_reasons_release_immediately_and_all_reasons_must_clear() {
        let t = Instant::now();
        let mut g = Global {
            locked: true,
            saver: true,
            manual: true,
            ..Default::default()
        };
        assert_eq!(State::Active.update(g, None, t), State::Deep);
        g.locked = false;
        assert_eq!(State::Deep.update(g, None, t), State::Deep);
        g.saver = false;
        assert_eq!(State::Deep.update(g, None, t), State::Deep);
        g.manual = false;
        assert_eq!(
            State::Deep.update(g, Some(Cover::Fullscreen), t),
            State::Deep
        );
        assert_eq!(State::Deep.update(g, None, t), State::Active);
        for hard in [
            Global {
                sleeping: true,
                ..g
            },
            Global {
                display_off: true,
                ..g
            },
        ] {
            assert_eq!(State::Active.update(hard, None, t), State::Deep);
        }
    }
}
