use crate::Injector;
use megazord_protocol::{InputEvent, MouseButton};
use std::mem::size_of;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY,
};

/// Marca (`dwExtraInfo`) nos eventos injetados pelo Megazord, para a captura
/// poder ignorá-los e evitar loop de eventos.
pub const INJECTED_MARK: usize = 0x4D5A_5244; // "MZRD"

/// Um "tick" de scroll no Windows.
const WHEEL_DELTA: i32 = 120;

/// Bit 0xE000 no `code` indica scancode estendido (setas, Ctrl direito, etc.):
/// `code = 0xE000 | scancode`.
const EXTENDED_PREFIX: u32 = 0xE000;

#[derive(Default)]
pub struct WindowsInjector;

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECTED_MARK,
            },
        },
    }
}

fn key(code: u32, pressed: bool) -> INPUT {
    let mut flags: KEYBD_EVENT_FLAGS = KEYEVENTF_SCANCODE;
    if code & EXTENDED_PREFIX == EXTENDED_PREFIX {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !pressed {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: (code & 0xFF) as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECTED_MARK,
            },
        },
    }
}

/// Converte um evento do protocolo em entradas do `SendInput`.
fn to_inputs(event: &InputEvent) -> Vec<INPUT> {
    match *event {
        InputEvent::MouseMove { dx, dy } => vec![mouse(MOUSEEVENTF_MOVE, dx, dy, 0)],
        InputEvent::MouseButton { button, pressed } => {
            let (flags, data) = match (button, pressed) {
                (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
                (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
                (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
                (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                (MouseButton::X1, true) => (MOUSEEVENTF_XDOWN, 1),
                (MouseButton::X1, false) => (MOUSEEVENTF_XUP, 1),
                (MouseButton::X2, true) => (MOUSEEVENTF_XDOWN, 2),
                (MouseButton::X2, false) => (MOUSEEVENTF_XUP, 2),
            };
            vec![mouse(flags, 0, 0, data)]
        }
        InputEvent::Scroll { dx, dy } => {
            let mut v = Vec::new();
            if dy != 0 {
                v.push(mouse(MOUSEEVENTF_WHEEL, 0, 0, dy));
            }
            if dx != 0 {
                v.push(mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx));
            }
            v
        }
        InputEvent::Key { code, pressed } => vec![key(code, pressed)],
    }
}

impl Injector for WindowsInjector {
    fn inject(&mut self, event: &InputEvent) -> anyhow::Result<()> {
        let inputs = to_inputs(event);
        if inputs.is_empty() {
            return Ok(());
        }
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        anyhow::ensure!(
            sent as usize == inputs.len(),
            "SendInput injetou {sent}/{} eventos (janela elevada/UAC bloqueando?)",
            inputs.len()
        );
        Ok(())
    }
}

/// Valor de scroll de `n` ticks (positivo = para cima/direita).
pub fn wheel_ticks(n: i32) -> i32 {
    n * WHEEL_DELTA
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mi(i: &INPUT) -> MOUSEINPUT {
        unsafe { i.Anonymous.mi }
    }
    fn ki(i: &INPUT) -> KEYBDINPUT {
        unsafe { i.Anonymous.ki }
    }

    #[test]
    fn move_is_relative() {
        let v = to_inputs(&InputEvent::MouseMove { dx: 5, dy: -7 });
        assert_eq!(v.len(), 1);
        let m = mi(&v[0]);
        assert_eq!((m.dx, m.dy), (5, -7));
        assert_eq!(m.dwFlags, MOUSEEVENTF_MOVE);
        assert_eq!(m.dwExtraInfo, INJECTED_MARK);
    }

    #[test]
    fn button_flags() {
        let v = to_inputs(&InputEvent::MouseButton { button: MouseButton::Right, pressed: false });
        assert_eq!(mi(&v[0]).dwFlags, MOUSEEVENTF_RIGHTUP);
        let v = to_inputs(&InputEvent::MouseButton { button: MouseButton::X2, pressed: true });
        assert_eq!(mi(&v[0]).dwFlags, MOUSEEVENTF_XDOWN);
        assert_eq!(mi(&v[0]).mouseData, 2);
    }

    #[test]
    fn scroll_splits_axes() {
        let v = to_inputs(&InputEvent::Scroll { dx: 0, dy: -120 });
        assert_eq!(v.len(), 1);
        assert_eq!(mi(&v[0]).mouseData as i32, -120);
        assert_eq!(to_inputs(&InputEvent::Scroll { dx: 120, dy: 120 }).len(), 2);
        assert!(to_inputs(&InputEvent::Scroll { dx: 0, dy: 0 }).is_empty());
    }

    #[test]
    fn key_uses_scancode_and_extended() {
        let k = ki(&to_inputs(&InputEvent::Key { code: 0x23, pressed: true })[0]);
        assert_eq!(k.wScan, 0x23);
        assert_eq!(k.dwFlags, KEYEVENTF_SCANCODE);
        let k = ki(&to_inputs(&InputEvent::Key { code: 0xE04B, pressed: false })[0]);
        assert_eq!(k.wScan, 0x4B);
        assert_eq!(k.dwFlags, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
    }
}
