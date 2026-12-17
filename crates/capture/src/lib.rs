//! Captura de entrada no servidor.
//! TODO (etapa 1): hooks de baixo nível no Windows (WH_MOUSE_LL / WH_KEYBOARD_LL).

use megazord_protocol::InputEvent;

/// Retorne `true` para suprimir o evento (quando o foco está em um cliente remoto).
pub type EventHandler = Box<dyn FnMut(&InputEvent) -> bool + Send>;

pub trait Capture {
    fn start(&mut self, handler: EventHandler) -> anyhow::Result<()>;
    fn stop(&mut self);
}

#[cfg(windows)]
pub mod windows_impl;

#[cfg(windows)]
pub use windows_impl::{cursor_pos, warp_cursor, WindowsCapture as PlatformCapture};
