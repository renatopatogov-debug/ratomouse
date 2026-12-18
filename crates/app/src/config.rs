//! Configuração em `megazord.toml`, ao lado do executável.
//! Argumentos na linha de comando têm prioridade sobre o arquivo.

use anyhow::{Context, Result};
use megazord_net::DEFAULT_PORT;
use megazord_protocol::Edge;
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "megazord.toml";

pub const TEMPLATE: &str = r#"# Configuração do Megazord. Linhas com # são ignoradas.

# Nome que este PC mostra para o outro (padrão: nome do computador).
# name = "notebook"

# Porta TCP (igual nos dois PCs).
# port = 24800

# Só no servidor: lado onde fica o outro PC: "left", "right", "top" ou "bottom".
# client_side = "right"

# Só no cliente e opcional: IP do PC servidor. Sem ele, é procurado na rede.
# server_ip = "192.168.0.10"
"#;

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub name: Option<String>,
    pub port: u16,
    pub client_side: Edge,
    pub server_ip: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { name: None, port: DEFAULT_PORT, client_side: Edge::Right, server_ip: None }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        // O Bloco de Notas pode gravar um BOM no início do arquivo.
        Ok(toml::from_str(text.trim_start_matches('\u{feff}'))?)
    }

    /// Arquivo ausente não é erro: vale o padrão. Arquivo inválido é.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).with_context(|| format!("erro em {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("não consegui ler {}", path.display())),
        }
    }
}

pub fn default_path() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("caminho do executável")?;
    Ok(exe.with_file_name(FILE_NAME))
}

/// Cria o arquivo de exemplo se ainda não existir (nunca sobrescreve).
pub fn init(path: &Path) -> Result<bool> {
    use std::io::Write;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut f) => {
            f.write_all(TEMPLATE.as_bytes())?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e).with_context(|| format!("não consegui criar {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_is_all_defaults() {
        let c = Config::parse(TEMPLATE).unwrap();
        assert_eq!(c.port, DEFAULT_PORT);
        assert_eq!(c.client_side, Edge::Right);
        assert!(c.name.is_none() && c.server_ip.is_none());
    }

    #[test]
    fn reads_values_with_bom() {
        let c = Config::parse("\u{feff}client_side = \"left\"\nserver_ip = \"10.0.0.2\"\nport = 5000\n").unwrap();
        assert_eq!(c.client_side, Edge::Left);
        assert_eq!(c.server_ip.as_deref(), Some("10.0.0.2"));
        assert_eq!(c.port, 5000);
    }

    #[test]
    fn typo_is_an_error() {
        assert!(Config::parse("sever_ip = \"10.0.0.2\"").is_err());
        assert!(Config::parse("client_side = \"direita\"").is_err());
    }
}
