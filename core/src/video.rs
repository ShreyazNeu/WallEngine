#[derive(Debug, PartialEq, Eq)]
pub enum Decoder {
    Hardware,
    Software,
}

impl Decoder {
    pub fn check(active: Option<&str>, allow_software: bool) -> Result<Self, &'static str> {
        match active {
            Some("d3d11va" | "d3d11va-copy") => Ok(Self::Hardware),
            Some("no" | "") | None if allow_software => Ok(Self::Software),
            _ => Err(
                "No verified D3D11 hardware decoder. Software decoding requires --allow-software.",
            ),
        }
    }
}

/// An interrupted transaction may have stopped either side of SetWallpaper.
pub fn can_resume(
    current: Option<&str>,
    applied: &str,
    pending: Option<&str>,
    original_exists: bool,
) -> bool {
    original_exists && current.is_some_and(|path| path == applied || Some(path) == pending)
}

pub fn restore(current: Option<&str>, applied: &str, original_exists: bool) -> bool {
    original_exists && current == Some(applied)
}

/// A backend owns all output resources between init and pause/destroy.
pub trait Renderer: Sized {
    type Source;
    type Position;
    type Error;
    fn init(source: Self::Source) -> Result<Self, Self::Error>;
    fn resize(&mut self, width: u32, height: u32) -> Result<(), Self::Error>;
    /// Drain backend events and report a newly available frame.
    fn frame(&mut self) -> Result<bool, Self::Error>;
    fn pause(self) -> Result<Self::Position, Self::Error>;
    fn resume(source: Self::Source, position: Self::Position) -> Result<Self, Self::Error>;
    fn destroy(self);
}
