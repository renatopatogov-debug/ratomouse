//! Código de pareamento, guardado em `megazord.key` ao lado do executável.

use anyhow::{Context, Result};
use megazord_net::secure::{generate_code, normalize_code};
use std::path::PathBuf;

pub fn path() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("caminho do executável")?;
    Ok(exe.with_file_name("megazord.key"))
}

pub fn save(code: &str) -> Result<()> {
    let p = path()?;
    std::fs::write(&p, normalize_code(code)?).with_context(|| format!("não consegui gravar {}", p.display()))
}

fn read() -> Result<Option<String>> {
    let p = path()?;
    match std::fs::read_to_string(&p) {
        Ok(t) => Ok(Some(normalize_code(&t).with_context(|| format!("erro em {}", p.display()))?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("não consegui ler {}", p.display())),
    }
}

/// Cliente: o código precisa ter vindo do servidor.
pub fn load() -> Result<String> {
    read()?.context("este PC não está pareado: rode `megazord pair <código>` com o código do servidor")
}

/// Servidor: cria o código na primeira vez.
pub fn load_or_create() -> Result<String> {
    if let Some(c) = read()? {
        return Ok(c);
    }
    let c = generate_code()?;
    save(&c)?;
    Ok(c)
}
