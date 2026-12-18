//! Área de transferência: só texto (Unicode).

#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
pub use windows_impl::{get_files, get_text, sequence, set_files, set_text};

#[cfg(not(windows))]
pub fn get_text() -> Option<String> {
    None
}
#[cfg(not(windows))]
pub fn set_text(_: &str) -> anyhow::Result<()> {
    anyhow::bail!("clipboard só implementado no Windows")
}
#[cfg(not(windows))]
pub fn sequence() -> u32 {
    0
}
#[cfg(not(windows))]
pub fn get_files() -> Option<Vec<std::path::PathBuf>> {
    None
}
#[cfg(not(windows))]
pub fn set_files(_: &[std::path::PathBuf]) -> anyhow::Result<()> {
    anyhow::bail!("clipboard só implementado no Windows")
}
