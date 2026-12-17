//! Injeção de entrada no cliente.
//! O Android terá seus backends (Shizuku, acessibilidade...) no app Kotlin,
//! implementando a mesma ideia desta trait.

use megazord_protocol::InputEvent;

pub trait Injector {
    fn inject(&mut self, event: &InputEvent) -> anyhow::Result<()>;
}

#[cfg(windows)]
pub mod windows_impl;

#[cfg(windows)]
pub use windows_impl::WindowsInjector as PlatformInjector;
