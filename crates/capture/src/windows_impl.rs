//! Captura com hooks de baixo nível (`WH_MOUSE_LL` / `WH_KEYBOARD_LL`).
//!
//! Os hooks rodam numa thread própria com message loop. Eventos injetados
//! (inclusive os do Megazord) passam direto: não são reportados nem suprimidos,
//! o que evita loop de eventos.
//!
//! Hotkey de emergência: **Ctrl + Alt + Pause**. Ela nunca é suprimida e
//! dispara o callback de `with_emergency`, que deve devolver o foco ao local.

use crate::{Capture, EventHandler};
use anyhow::Context;
use megazord_protocol::{InputEvent, MouseButton};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

const LLMHF_INJECTED: u32 = 0x01;
const LLKHF_EXTENDED: u32 = 0x01;
const LLKHF_INJECTED: u32 = 0x10;

const VK_PAUSE: u32 = 0x13;
const VK_CTRL: [u32; 3] = [0x11, 0xA2, 0xA3];
const VK_ALT: [u32; 3] = [0x12, 0xA4, 0xA5];

static WARP_PENDING: AtomicBool = AtomicBool::new(false);
static WARP_X: AtomicI32 = AtomicI32::new(0);
static WARP_Y: AtomicI32 = AtomicI32::new(0);

/// Posição atual do cursor (coordenadas da tela primária).
pub fn cursor_pos() -> (i32, i32) {
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Move o cursor e avisa o hook, para que o salto não vire um delta gigante.
pub fn warp_cursor(x: i32, y: i32) {
    WARP_X.store(x, Ordering::SeqCst);
    WARP_Y.store(y, Ordering::SeqCst);
    WARP_PENDING.store(true, Ordering::SeqCst);
    unsafe {
        let _ = SetCursorPos(x, y);
    }
}

pub type Emergency = Arc<dyn Fn() + Send + Sync>;

struct HookState {
    handler: EventHandler,
    emergency: Option<Emergency>,
    /// Última posição do cursor real. Só avança quando o evento NÃO é suprimido
    /// (cursor suprimido fica parado, então o delta continua relativo a ele).
    last: Option<(i32, i32)>,
    ctrl: bool,
    alt: bool,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut HookState) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

impl HookState {
    fn on_mouse(&mut self, msg: u32, ms: &MSLLHOOKSTRUCT) -> bool {
        let hi = (ms.mouseData >> 16) as u16;
        let button = |b, pressed| Some(InputEvent::MouseButton { button: b, pressed });
        let event = match msg {
            WM_MOUSEMOVE => {
                let (x, y) = (ms.pt.x, ms.pt.y);
                if WARP_PENDING.swap(false, Ordering::SeqCst) {
                    let t = (WARP_X.load(Ordering::SeqCst), WARP_Y.load(Ordering::SeqCst));
                    self.last = Some(t);
                    if (x, y) == t {
                        return false;
                    }
                }
                let Some((lx, ly)) = self.last else {
                    self.last = Some((x, y));
                    return false;
                };
                let (dx, dy) = (x - lx, y - ly);
                if dx == 0 && dy == 0 {
                    return false;
                }
                let suppress = (self.handler)(&InputEvent::MouseMove { dx, dy });
                if !suppress {
                    self.last = Some((x, y));
                }
                return suppress;
            }
            WM_LBUTTONDOWN => button(MouseButton::Left, true),
            WM_LBUTTONUP => button(MouseButton::Left, false),
            WM_RBUTTONDOWN => button(MouseButton::Right, true),
            WM_RBUTTONUP => button(MouseButton::Right, false),
            WM_MBUTTONDOWN => button(MouseButton::Middle, true),
            WM_MBUTTONUP => button(MouseButton::Middle, false),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let b = if hi == 1 { MouseButton::X1 } else { MouseButton::X2 };
                button(b, msg == WM_XBUTTONDOWN)
            }
            WM_MOUSEWHEEL => Some(InputEvent::Scroll { dx: 0, dy: hi as i16 as i32 }),
            WM_MOUSEHWHEEL => Some(InputEvent::Scroll { dx: hi as i16 as i32, dy: 0 }),
            _ => None,
        };
        match event {
            Some(e) => (self.handler)(&e),
            None => false,
        }
    }

    fn on_key(&mut self, msg: u32, kb: &KBDLLHOOKSTRUCT) -> bool {
        let pressed = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
        let vk = kb.vkCode;
        if VK_CTRL.contains(&vk) {
            self.ctrl = pressed;
        }
        if VK_ALT.contains(&vk) {
            self.alt = pressed;
        }
        if pressed && vk == VK_PAUSE && self.ctrl && self.alt {
            if let Some(f) = &self.emergency {
                f();
            }
            return false; // nunca suprime a hotkey de emergência
        }
        let mut code = kb.scanCode & 0xFF;
        if kb.flags.0 & LLKHF_EXTENDED != 0 {
            code |= 0xE000;
        }
        (self.handler)(&InputEvent::Key { code, pressed })
    }
}

unsafe extern "system" fn mouse_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let ms = &*(l.0 as *const MSLLHOOKSTRUCT);
        if ms.flags & LLMHF_INJECTED == 0 && with_state(|s| s.on_mouse(w.0 as u32, ms)) == Some(true) {
            return LRESULT(1);
        }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}

unsafe extern "system" fn keyboard_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let msg = w.0 as u32;
        let is_key = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP);
        if is_key && kb.flags.0 & LLKHF_INJECTED == 0 && with_state(|s| s.on_key(msg, kb)) == Some(true) {
            return LRESULT(1);
        }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}

#[derive(Default)]
pub struct WindowsCapture {
    emergency: Option<Emergency>,
    thread: Option<(JoinHandle<()>, u32)>,
}

impl WindowsCapture {
    /// Callback chamado (na thread dos hooks) ao apertar Ctrl+Alt+Pause.
    pub fn with_emergency(mut self, f: impl Fn() + Send + Sync + 'static) -> Self {
        self.emergency = Some(Arc::new(f));
        self
    }
}

impl Capture for WindowsCapture {
    fn start(&mut self, handler: EventHandler) -> anyhow::Result<()> {
        anyhow::ensure!(self.thread.is_none(), "captura já iniciada");
        let emergency = self.emergency.clone();
        let (tx, rx) = mpsc::channel::<Result<u32, String>>();

        let handle = std::thread::spawn(move || unsafe {
            // Garante que a thread tenha fila de mensagens antes de avisar o id.
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);

            let installed = (|| -> anyhow::Result<(HHOOK, HHOOK)> {
                let hmod = GetModuleHandleW(None).context("GetModuleHandleW")?;
                let hinst = HINSTANCE(hmod.0);
                let m = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0)
                    .context("hook de mouse")?;
                let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinst, 0)
                    .context("hook de teclado")?;
                Ok((m, k))
            })();

            let (mh, kh) = match installed {
                Ok(h) => h,
                Err(e) => {
                    let _ = tx.send(Err(format!("{e:#}")));
                    return;
                }
            };
            STATE.with(|s| {
                *s.borrow_mut() = Some(HookState {
                    handler,
                    emergency,
                    last: None,
                    ctrl: false,
                    alt: false,
                })
            });
            let _ = tx.send(Ok(GetCurrentThreadId()));

            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(mh);
            let _ = UnhookWindowsHookEx(kh);
            STATE.with(|s| *s.borrow_mut() = None);
        });

        match rx.recv() {
            Ok(Ok(tid)) => {
                self.thread = Some((handle, tid));
                Ok(())
            }
            Ok(Err(e)) => anyhow::bail!("falha ao instalar hooks: {e}"),
            Err(_) => anyhow::bail!("thread de captura terminou inesperadamente"),
        }
    }

    fn stop(&mut self) {
        if let Some((handle, tid)) = self.thread.take() {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = handle.join();
        }
    }
}

impl Drop for WindowsCapture {
    fn drop(&mut self) {
        self.stop();
    }
}
