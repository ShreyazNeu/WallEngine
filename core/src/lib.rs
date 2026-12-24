//! Startup policy shared by Windows entry points.
pub mod layout;
pub mod video;
pub const MIN_SUPPORTED_BUILD: u32 = 26100;

pub fn start<T>(build: Option<u32>, desktop: impl FnOnce() -> T) -> Result<T, &'static str> {
    match build {
        Some(n) if n >= MIN_SUPPORTED_BUILD => Ok(desktop()),
        Some(_) => Err("WallEngine requires Windows 11 24H2 or newer."),
        None => Err("WallEngine could not verify the Windows build."),
    }
}
pub mod config;
pub mod pause;
pub mod preferences;
pub mod project;
pub mod shader;
