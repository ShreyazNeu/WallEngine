use crate::layout::Rect;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default)]
pub struct Playback {
    pub seconds: f64,
    pub frame: u32,
}

#[repr(C)]
#[derive(Default, Debug)]
pub struct Inputs {
    pub resolution: [f32; 2],
    pub time: f32,
    pub frame: u32,
    pub mouse: [f32; 2],
    padding: [u32; 2],
}
const _: () = assert!(size_of::<Inputs>() == 32 && std::mem::offset_of!(Inputs, mouse) == 16);

pub fn extent(bounds: Rect, scale: f32) -> Result<[u32; 2], &'static str> {
    if !(scale > 0.0 && scale <= 1.0) || bounds.width <= 0 || bounds.height <= 0 {
        return Err("invalid shader scale or extent");
    }
    Ok([bounds.width, bounds.height].map(|d| ((d as f32 * scale).round() as u32).max(1)))
}

impl Playback {
    pub fn inputs(self, bounds: Rect, size: [u32; 2], cursor: [i32; 2]) -> Inputs {
        let [w, h] = size.map(|n| n as f32);
        Inputs {
            resolution: [w, h],
            time: self.seconds as f32,
            frame: self.frame,
            mouse: [
                (cursor[0] as f32 - bounds.x as f32) * w / bounds.width as f32,
                (cursor[1] as f32 - bounds.y as f32) * h / bounds.height as f32,
            ],
            padding: [0; 2],
        }
    }
}

// Advance to the first future slot, even after a slow present.
pub fn next_tick(elapsed: Duration, fps: u32) -> (Duration, u64) {
    let slot = (elapsed.as_nanos() * u128::from(fps) / 1_000_000_000) + 1;
    (
        Duration::from_nanos((slot * 1_000_000_000).div_ceil(u128::from(fps)) as u64),
        slot as u64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scaled_physical_pixels() {
        let r = Rect {
            x: -2001,
            y: 100,
            width: 2001,
            height: 1000,
        };
        let s = extent(r, 0.5).unwrap();
        assert_eq!(s, [1001, 500]);
        assert_eq!(
            Playback::default().inputs(r, s, [-2001, 600]).mouse,
            [0., 250.]
        );
        assert!(extent(Rect { width: 0, ..r }, 1.).is_err());
        for scale in [0., -1., 1.1, f32::NAN] {
            assert!(extent(r, scale).is_err());
        }
        assert_eq!(extent(r, 0.0001).unwrap(), [1, 1]);
    }
    #[test]
    fn missed_slots_do_not_burst() {
        assert_eq!(
            next_tick(Duration::from_millis(105), 30),
            (Duration::from_nanos(133333334), 4)
        );
    }
}
