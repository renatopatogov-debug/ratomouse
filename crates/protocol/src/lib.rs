//! Protocolo do Megazord: mensagens trocadas entre servidor (PC com mouse físico)
//! e clientes (outros PCs e o app Android).
//!
//! Formato no fio: JSON com o discriminador `"type"` (em snake_case), por exemplo
//! `{"type":"input","event":{"type":"mouse_move","dx":3,"dy":-4}}`. Isso mapeia direto
//! para classes `sealed` do Kotlin (`kotlinx.serialization`, `classDiscriminator = "type"`).

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// Evento de entrada independente de plataforma.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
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
#[serde(tag = "type", rename_all = "snake_case")]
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
    Input { event: InputEvent },
    Clipboard { text: String },
    /// Início de um envio de arquivos; `total` é o tamanho somado em bytes.
    FilesBegin { total: u64 },
    /// Novo arquivo ou pasta. `path` é relativo e separado por `/`.
    FileEntry { path: String, dir: bool },
    /// Pedaço (base64) do arquivo aberto pelo último `FileEntry`.
    FileData { data: String },
    FilesEnd,
    FilesCancel,
    Ping,
    Pong,
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("falha de serialização: {0}")]
    Json(#[from] serde_json::Error),
}

pub fn encode(msg: &Message) -> Result<Vec<u8>, CodecError> {
    Ok(serde_json::to_vec(msg)?)
}

pub fn decode(bytes: &[u8]) -> Result<Message, CodecError> {
    Ok(serde_json::from_slice(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(m: &Message) -> String {
        String::from_utf8(encode(m).unwrap()).unwrap()
    }

    #[test]
    fn roundtrip() {
        let m = Message::Input { event: InputEvent::MouseMove { dx: 3, dy: -4 } };
        assert_eq!(decode(&encode(&m).unwrap()).unwrap(), m);
    }

    /// Congela o formato no fio: o app Android depende destes nomes.
    #[test]
    fn wire_format_is_stable() {
        assert_eq!(
            json(&Message::Input { event: InputEvent::MouseMove { dx: 3, dy: -4 } }),
            r#"{"type":"input","event":{"type":"mouse_move","dx":3,"dy":-4}}"#
        );
        assert_eq!(
            json(&Message::Input {
                event: InputEvent::MouseButton { button: MouseButton::X1, pressed: true }
            }),
            r#"{"type":"input","event":{"type":"mouse_button","button":"x1","pressed":true}}"#
        );
        assert_eq!(
            json(&Message::Input { event: InputEvent::Key { code: 35, pressed: false } }),
            r#"{"type":"input","event":{"type":"key","code":35,"pressed":false}}"#
        );
        assert_eq!(json(&Message::Enter { edge: Edge::Left, pos: 0.5 }), r#"{"type":"enter","edge":"left","pos":0.5}"#);
        assert_eq!(json(&Message::Leave { pos: 0.25 }), r#"{"type":"leave","pos":0.25}"#);
        assert_eq!(json(&Message::Clipboard { text: "oi".into() }), r#"{"type":"clipboard","text":"oi"}"#);
        assert_eq!(json(&Message::Ping), r#"{"type":"ping"}"#);
        let hello = Message::Hello {
            version: PROTOCOL_VERSION,
            name: "pc".into(),
            screen: ScreenInfo { width: 1920, height: 1080 },
            caps: Capabilities { real_cursor: true, keyboard: true, scroll: true, clipboard: false },
        };
        assert_eq!(
            json(&hello),
            r#"{"type":"hello","version":2,"name":"pc","screen":{"width":1920,"height":1080},"caps":{"real_cursor":true,"keyboard":true,"scroll":true,"clipboard":false}}"#
        );
    }
}
