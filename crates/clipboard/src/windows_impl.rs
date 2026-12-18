use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::{thread::sleep, time::Duration};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData, GetClipboardSequenceNumber,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;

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
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    set_data(CF_UNICODETEXT, &bytes)
}

/// Muda a cada alteração do clipboard, por qualquer programa.
pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// Arquivos e pastas copiados no Explorer.
pub fn get_files() -> Option<Vec<PathBuf>> {
    open().ok()?;
    let files = unsafe {
        let mut out = None;
        if let Ok(h) = GetClipboardData(CF_HDROP) {
            let drop = HDROP(h.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let mut list = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, Some(&mut buf));
                list.push(PathBuf::from(OsString::from_wide(&buf[..len])));
            }
            if !list.is_empty() {
                out = Some(list);
            }
        }
        let _ = CloseClipboard();
        out
    };
    files
}

pub fn set_files(paths: &[PathBuf]) -> anyhow::Result<()> {
    // Cabeçalho DROPFILES (20 bytes): deslocamento da lista, ponto, fNC, fWide.
    let mut bytes = Vec::new();
    for field in [20u32, 0, 0, 0, 1] {
        bytes.extend(field.to_le_bytes());
    }
    for p in paths {
        bytes.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    bytes.extend([0, 0]);
    set_data(CF_HDROP, &bytes)
}

fn set_data(format: u32, bytes: &[u8]) -> anyhow::Result<()> {
    open()?;
    let res = unsafe {
        let r = (|| -> anyhow::Result<()> {
            EmptyClipboard()?;
            let hg = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let p = GlobalLock(hg) as *mut u8;
            anyhow::ensure!(!p.is_null(), "GlobalLock falhou");
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(hg);
            // Em caso de sucesso o sistema passa a ser dono da memória.
            SetClipboardData(format, HANDLE(hg.0))?;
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
        let files = vec![PathBuf::from(r"C:\Windows\notepad.exe"), PathBuf::from(r"C:\ação ✓.txt")];
        let before = sequence();
        set_files(&files).unwrap();
        assert_eq!(get_files(), Some(files));
        assert_ne!(sequence(), before);
        if let Some(o) = original {
            let _ = set_text(&o); // devolve o que o usuário tinha
        }
    }
}
