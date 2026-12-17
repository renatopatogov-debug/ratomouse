//! Área de transferência: só texto (Unicode).

#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
pub use windows_impl::{get_text, set_text};

#[cfg(not(windows))]
pub fn get_text() -> Option<String> {
    None
}
#[cfg(not(windows))]
pub fn set_text(_: &str) -> anyhow::Result<()> {
    anyhow::bail!("clipboard só implementado no Windows")
}
