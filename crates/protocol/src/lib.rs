//! Protocolo do Megazord: mensagens trocadas entre servidor (PC com mouse físico)
//! e clientes (outros PCs e o app Android).

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// Evento de entrada independente de plataforma.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InputEvent {
    MouseMove { dx: i32, dy: i32 },
    MouseButton { button: MouseButton, pressed: bool },
    Scroll { dx: i32, dy: i32 },
    /// `code` é o scancode de hardware (neutro quanto ao layout).
    Key { code: u32, pressed: bool },
}

/// O que um cliente consegue fazer (o backend Android varia).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub real_cursor: bool,
    pub keyboard: bool,
    pub scroll: bool,
    pub clipboard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenInfo {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    Hello {
        version: u16,
        name: String,
        screen: ScreenInfo,
        caps: Capabilities,
    },
    /// O cursor entrou nesta tela, na posição normalizada (0.0..1.0) da borda.
    Enter { edge: Edge, pos: f32 },
    /// O cursor saiu da tela pela borda de entrada, na posição normalizada (0.0..1.0).
    /// Cliente → servidor: o cursor voltou. Servidor → cliente: o foco voltou ao local.
    Leave { pos: f32 },
    Input(InputEvent),
    Clipboard(String),
    Ping,
    Pong,
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("falha de serialização: {0}")]
    Bincode(#[from] bincode::Error),
}

pub fn encode(msg: &Message) -> Result<Vec<u8>, CodecError> {
    Ok(bincode::serialize(msg)?)
}

pub fn decode(bytes: &[u8]) -> Result<Message, CodecError> {
    Ok(bincode::deserialize(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let m = Message::Input(InputEvent::MouseMove { dx: 3, dy: -4 });
        assert_eq!(decode(&encode(&m).unwrap()).unwrap(), m);
    }
}
