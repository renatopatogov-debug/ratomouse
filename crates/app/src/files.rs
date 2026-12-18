//! Sincronização do clipboard (texto e arquivos) na troca de foco.
//!
//! Arquivos vão em pedaços pela mesma conexão, intercalados com mouse e teclado.
//! No destino são gravados numa pasta nova em `%TEMP%\megazord-files` e só então
//! entram no clipboard.

use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use megazord_protocol::Message;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_TEXT: usize = 512 * 1024;
const MAX_TOTAL: u64 = 2 << 30; // 2 GB
const MAX_ENTRIES: usize = 10_000;
const CHUNK: usize = 32 * 1024;

struct Entry {
    source: PathBuf,
    path: String,
    dir: bool,
}

/// Lista o que será enviado. Links e junções são ignorados.
fn scan(roots: &[PathBuf]) -> Result<(Vec<Entry>, u64)> {
    let mut out = Vec::new();
    let mut total = 0;
    let mut stack = Vec::new();
    for r in roots {
        let name = r.file_name().context("não é possível enviar uma unidade inteira")?;
        stack.push((r.clone(), name.to_string_lossy().into_owned()));
    }
    while let Some((source, path)) = stack.pop() {
        let meta = std::fs::symlink_metadata(&source)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let dir = meta.is_dir();
        if dir {
            for child in std::fs::read_dir(&source)? {
                let child = child?;
                let name = child.file_name().to_string_lossy().into_owned();
                stack.push((child.path(), format!("{path}/{name}")));
            }
        } else {
            total += meta.len();
        }
        out.push(Entry { source, path, dir });
        anyhow::ensure!(out.len() <= MAX_ENTRIES, "itens demais (limite {MAX_ENTRIES})");
        anyhow::ensure!(total <= MAX_TOTAL, "arquivos grandes demais (limite 2 GB)");
    }
    // A pasta pai vem sempre antes do que está dentro dela.
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((out, total))
}

struct Outgoing {
    entries: std::vec::IntoIter<Entry>,
    file: Option<File>,
}

impl Outgoing {
    fn new(entries: Vec<Entry>) -> Self {
        Self { entries: entries.into_iter(), file: None }
    }

    /// Próxima mensagem; `None` depois de `FilesEnd`.
    fn step(&mut self) -> Result<Message> {
        if let Some(f) = &mut self.file {
            let mut buf = vec![0; CHUNK];
            let n = f.read(&mut buf)?;
            if n > 0 {
                return Ok(Message::FileData { data: BASE64.encode(&buf[..n]) });
            }
            self.file = None;
        }
        let Some(e) = self.entries.next() else { return Ok(Message::FilesEnd) };
        if !e.dir {
            self.file = Some(File::open(&e.source).with_context(|| format!("{}", e.source.display()))?);
        }
        Ok(Message::FileEntry { path: e.path, dir: e.dir })
    }
}

/// Recusa caminhos que sairiam da pasta de destino.
fn safe_join(base: &Path, rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    let ok = !rel.is_empty()
        && !rel.contains(['\\', ':'])
        && p.components().all(|c| matches!(c, Component::Normal(_)));
    anyhow::ensure!(ok, "caminho recusado: {rel:?}");
    Ok(base.join(p))
}

struct Incoming {
    dir: PathBuf,
    roots: Vec<PathBuf>,
    file: Option<File>,
    total: u64,
    received: u64,
    entries: usize,
    /// Sequência do clipboard no início: se mudar, o usuário copiou outra coisa.
    clip_seq: u32,
}

impl Incoming {
    fn new(dir: PathBuf, total: u64) -> Result<Self> {
        anyhow::ensure!(total <= MAX_TOTAL, "arquivos grandes demais");
        std::fs::create_dir_all(&dir)?;
        let clip_seq = megazord_clipboard::sequence();
        Ok(Self { dir, roots: Vec::new(), file: None, total, received: 0, entries: 0, clip_seq })
    }

    fn entry(&mut self, rel: &str, dir: bool) -> Result<()> {
        self.file = None;
        self.entries += 1;
        anyhow::ensure!(self.entries <= MAX_ENTRIES, "itens demais");
        let target = safe_join(&self.dir, rel)?;
        if !rel.contains('/') {
            self.roots.push(target.clone());
        }
        if dir {
            std::fs::create_dir(&target)?;
        } else {
            // `create_new`: nunca sobrescreve nada.
            self.file = Some(std::fs::OpenOptions::new().write(true).create_new(true).open(&target)?);
        }
        Ok(())
    }

    fn data(&mut self, data: &str) -> Result<()> {
        let bytes = BASE64.decode(data)?;
        self.received += bytes.len() as u64;
        anyhow::ensure!(self.received <= MAX_TOTAL, "arquivos grandes demais");
        self.file.as_mut().context("dados sem arquivo")?.write_all(&bytes)?;
        Ok(())
    }
}

enum Local {
    Files(Result<(Vec<Entry>, u64)>),
    Text(String),
}

fn read_local() -> Option<Local> {
    if let Some(files) = megazord_clipboard::get_files() {
        return Some(Local::Files(scan(&files)));
    }
    megazord_clipboard::get_text().map(Local::Text)
}

pub struct ClipSync {
    /// Última sequência já sincronizada: só o que for copiado depois é enviado.
    seen: u32,
    outgoing: Option<Outgoing>,
    incoming: Option<Incoming>,
}

impl ClipSync {
    pub fn new() -> Self {
        Self { seen: megazord_clipboard::sequence(), outgoing: None, incoming: None }
    }

    /// Chamado na troca de foco: o que mandar já, se algo novo foi copiado.
    pub async fn local_changed(&mut self) -> Vec<Message> {
        let seq = megazord_clipboard::sequence();
        if seq == self.seen {
            return Vec::new();
        }
        self.seen = seq;
        let mut out = Vec::new();
        if self.outgoing.take().is_some() {
            out.push(Message::FilesCancel);
        }
        match tokio::task::spawn_blocking(read_local).await.ok().flatten() {
            Some(Local::Text(text)) if !text.is_empty() && text.len() <= MAX_TEXT => {
                out.push(Message::Clipboard { text })
            }
            Some(Local::Files(Ok((entries, total)))) => {
                println!("[arquivos] enviando {} itens ({:.1} MB)...", entries.len(), total as f64 / 1e6);
                self.outgoing = Some(Outgoing::new(entries));
                out.push(Message::FilesBegin { total });
            }
            Some(Local::Files(Err(e))) => println!("[arquivos] não enviado: {e:#}"),
            _ => {}
        }
        out
    }

    pub fn sending(&self) -> bool {
        self.outgoing.is_some()
    }

    pub fn next_chunk(&mut self) -> Option<Message> {
        let step = self.outgoing.as_mut()?.step();
        match step {
            Ok(Message::FilesEnd) => {
                self.outgoing = None;
                println!("[arquivos] envio concluído");
                Some(Message::FilesEnd)
            }
            Ok(m) => Some(m),
            Err(e) => {
                self.outgoing = None;
                println!("[arquivos] envio cancelado: {e:#}");
                Some(Message::FilesCancel)
            }
        }
    }

    /// Trata as mensagens de clipboard; ignora as demais.
    pub async fn receive(&mut self, message: Message) {
        if let Err(e) = self.apply(message) {
            self.incoming = None;
            println!("[arquivos] recebimento cancelado: {e:#}");
        }
    }

    fn apply(&mut self, message: Message) -> Result<()> {
        match message {
            Message::Clipboard { text } if text.len() <= MAX_TEXT => {
                self.incoming = None;
                megazord_clipboard::set_text(&text)?;
                self.seen = megazord_clipboard::sequence();
            }
            Message::FilesBegin { total } => {
                let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
                let dir = std::env::temp_dir().join("megazord-files").join(stamp.to_string());
                println!("[arquivos] recebendo {:.1} MB...", total as f64 / 1e6);
                self.incoming = Some(Incoming::new(dir, total)?);
            }
            // Depois de um erro, o resto do envio é ignorado.
            Message::FileEntry { path, dir } => {
                if let Some(i) = &mut self.incoming {
                    i.entry(&path, dir)?;
                }
            }
            Message::FileData { data } => {
                if let Some(i) = &mut self.incoming {
                    i.data(&data)?;
                }
            }
            Message::FilesCancel => self.incoming = None,
            Message::FilesEnd => {
                if let Some(mut i) = self.incoming.take() {
                    i.file = None;
                    anyhow::ensure!(i.received >= i.total, "envio incompleto");
                    if megazord_clipboard::sequence() != i.clip_seq {
                        println!("[arquivos] você copiou outra coisa; arquivos em {}", i.dir.display());
                    } else {
                        megazord_clipboard::set_files(&i.roots)?;
                        self.seen = megazord_clipboard::sequence();
                        println!("[arquivos] pronto: pode colar (Ctrl+V)");
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("megazord-teste-{name}-{stamp}"))
    }

    #[test]
    fn folder_roundtrip() {
        let (src, dst) = (scratch("src"), scratch("dst"));
        let root = src.join("pasta ação");
        std::fs::create_dir_all(root.join("vazia")).unwrap();
        let big: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
        std::fs::write(root.join("grande.bin"), &big).unwrap();
        std::fs::write(root.join("zero.txt"), b"").unwrap();

        let (entries, total) = scan(&[root]).unwrap();
        assert_eq!(total, 100_000);
        let mut out = Outgoing::new(entries);
        let mut inc = Incoming::new(dst.clone(), total).unwrap();
        loop {
            match out.step().unwrap() {
                Message::FileEntry { path, dir } => inc.entry(&path, dir).unwrap(),
                Message::FileData { data } => inc.data(&data).unwrap(),
                Message::FilesEnd => break,
                other => panic!("{other:?}"),
            }
        }
        inc.file = None;

        let got = dst.join("pasta ação");
        assert_eq!(inc.roots, vec![got.clone()]);
        assert_eq!(std::fs::read(got.join("grande.bin")).unwrap(), big);
        assert!(got.join("vazia").is_dir() && got.join("zero.txt").is_file());
        let _ = std::fs::remove_dir_all(src);
        let _ = std::fs::remove_dir_all(dst);
    }

    #[test]
    fn rejects_paths_outside_destination() {
        let base = Path::new(r"C:\x");
        for bad in ["", "../a", "a/../../b", "/a", r"C:\a", r"a\..\b", "a:fluxo"] {
            assert!(safe_join(base, bad).is_err(), "{bad}");
        }
        assert!(safe_join(base, "pasta/arquivo.txt").is_ok());
    }
}
