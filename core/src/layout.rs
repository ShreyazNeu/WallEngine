//! Coordinates and sizes are physical pixels, including on scaled monitors.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fill,
    Fit,
    Stretch,
    Center,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub id: String,
    pub bounds: Rect,
    pub dpi: u32,
}

/// IDs to remove, create or replace. Unchanged monitors keep their windows.
pub fn changes<'a>(old: &'a [Monitor], new: &'a [Monitor]) -> Vec<&'a str> {
    old.iter()
        .filter(|m| !new.contains(m))
        .chain(
            new.iter()
                .filter(|m| !old.iter().any(|prev| prev.id == m.id)),
        )
        .map(|m| m.id.as_str())
        .collect()
}

impl Rect {
    /// Destination before clipping to the monitor. Odd remainders go right/bottom.
    pub fn place(self, source_width: i32, source_height: i32, mode: Fit) -> Option<Self> {
        if [self.width, self.height, source_width, source_height]
            .into_iter()
            .any(|n| n <= 0)
        {
            return None;
        }
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let (sw, sh) = (i64::from(source_width), i64::from(source_height));
        let round = |n: i64, d: i64| ((n + d / 2) / d).max(1);
        let (width, height) = match mode {
            Fit::Center => (sw, sh),
            Fit::Stretch => (w, h),
            Fit::Fill | Fit::Fit => {
                if (w * sh >= h * sw) == matches!(mode, Fit::Fill) {
                    (w, round(w * sh, sw))
                } else {
                    (round(h * sw, sh), h)
                }
            }
        };
        let x = i64::from(self.x) + (w - width).div_euclid(2);
        let y = i64::from(self.y) + (h - height).div_euclid(2);
        i32::try_from(x + width).ok()?;
        i32::try_from(y + height).ok()?;
        Some(Self {
            x: x.try_into().ok()?,
            y: y.try_into().ok()?,
            width: width.try_into().ok()?,
            height: height.try_into().ok()?,
        })
    }
}
