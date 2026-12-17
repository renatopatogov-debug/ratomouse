use std::{thread::sleep, time::Duration};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT: u32 = 13;

/// Outro app pode estar com o clipboard aberto: tenta algumas vezes.
fn open() -> anyhow::Result<()> {
    for _ in 0..10 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(20));
    }
    anyhow::bail!("não foi possível abrir o clipboard (em uso por outro app)")
}

/// Texto atual do clipboard, se houver.
pub fn get_text() -> Option<String> {
    open().ok()?;
    let text = unsafe {
        let mut out = None;
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
            if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
                let hg = HGLOBAL(h.0);
                let p = GlobalLock(hg) as *const u16;
                if !p.is_null() {
                    let mut len = 0;
                    while *p.add(len) != 0 {
                        len += 1;
                    }
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                    let _ = GlobalUnlock(hg);
                }
            }
        }
        let _ = CloseClipboard();
        out
    };
    text
}

pub fn set_text(text: &str) -> anyhow::Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    open()?;
    let res = unsafe {
        let r = (|| -> anyhow::Result<()> {
            EmptyClipboard()?;
            let hg = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let p = GlobalLock(hg) as *mut u16;
            anyhow::ensure!(!p.is_null(), "GlobalLock falhou");
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(hg);
            // Em caso de sucesso o sistema passa a ser dono da memória.
            SetClipboardData(CF_UNICODETEXT, HANDLE(hg.0))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        r
    };
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_unicode_and_restore() {
        let original = get_text();
        let sample = "olá, megazord! ação ✓\nlinha 2";
        set_text(sample).unwrap();
        assert_eq!(get_text().as_deref(), Some(sample));
        if let Some(o) = original {
            let _ = set_text(&o); // devolve o que o usuário tinha
        }
    }
}
