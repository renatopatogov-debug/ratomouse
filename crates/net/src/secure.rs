//! Canal cifrado (TLS 1.3) com pareamento por código.
//!
//! O servidor usa um certificado descartável. Quem garante a identidade é o código
//! de pareamento: cada lado prova que o conhece com um HMAC sobre o certificado e
//! dois números aleatórios. Um intermediário teria outro certificado e não sabe o
//! código, então a prova não bate. O código nunca trafega.
//!
//! Depois do TLS (bytes crus, dentro do canal):
//! 1. cliente → `nonce_c` (32)
//! 2. servidor → `nonce_s` (32) + HMAC(código, "server" | cert | nonce_c | nonce_s)
//! 3. cliente → HMAC(código, "client" | cert | nonce_c | nonce_s)
//! 4. servidor → 1 byte (1 = aceito)

use anyhow::{Context, Result};
use ring::{hmac, rand::SecureRandom, rand::SystemRandom};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::{ring as provider, verify_tls12_signature, verify_tls13_signature};
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    version::TLS13, ClientConfig, DigitallySignedStruct, Error as TlsError, ServerConfig,
    SignatureScheme,
};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

pub type SecureStream = TlsStream<TcpStream>;

const LIMIT: Duration = Duration::from_secs(5);
/// Sem 0/O e 1/I, para ditar o código sem confusão.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 16; // 80 bits

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).map_err(|_| anyhow::anyhow!("gerador aleatório falhou"))?;
    Ok(b)
}

/// Novo código, no formato `XXXX-XXXX-XXXX-XXXX`.
pub fn generate_code() -> Result<String> {
    let raw = random::<CODE_LEN>()?;
    let chars: Vec<char> = raw.iter().map(|b| ALPHABET[(*b % 32) as usize] as char).collect();
    Ok(chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

/// Aceita minúsculas, espaços e hífens; devolve a forma canônica.
pub fn normalize_code(input: &str) -> Result<String> {
    let clean: Vec<char> = input
        .trim_start_matches('\u{feff}')
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    anyhow::ensure!(
        clean.len() == CODE_LEN && clean.iter().all(|c| c.is_ascii() && ALPHABET.contains(&(*c as u8))),
        "código de pareamento inválido (são 16 letras/números, como XXXX-XXXX-XXXX-XXXX)"
    );
    Ok(clean.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

fn transcript(role: &str, cert: &[u8], nc: &[u8], ns: &[u8]) -> Vec<u8> {
    [role.as_bytes(), cert, nc, ns].concat()
}

fn mac_key(code: &str) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes())
}

/// Lado servidor. Guarda o certificado gerado ao iniciar.
pub struct Acceptor {
    tls: TlsAcceptor,
    cert: Vec<u8>,
    code: String,
}

impl Acceptor {
    pub fn new(code: &str) -> Result<Self> {
        let generated = rcgen::generate_simple_self_signed(vec!["megazord".to_string()])?;
        let cert = generated.cert.der().clone();
        let key = PrivateKeyDer::try_from(generated.key_pair.serialize_der())
            .map_err(|e| anyhow::anyhow!("chave TLS: {e}"))?;
        let config = ServerConfig::builder_with_provider(Arc::new(provider::default_provider()))
            .with_protocol_versions(&[&TLS13])?
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key)?;
        Ok(Self {
            tls: TlsAcceptor::from(Arc::new(config)),
            cert: cert.to_vec(),
            code: normalize_code(code)?,
        })
    }

    pub async fn accept(&self, tcp: TcpStream) -> Result<SecureStream> {
        timeout(LIMIT, self.accept_inner(tcp)).await.context("tempo esgotado no pareamento")?
    }

    async fn accept_inner(&self, tcp: TcpStream) -> Result<SecureStream> {
        let mut s = TlsStream::from(self.tls.accept(tcp).await.context("TLS")?);
        let key = mac_key(&self.code);
        let mut nc = [0u8; 32];
        s.read_exact(&mut nc).await?;
        let ns = random::<32>()?;
        let proof = hmac::sign(&key, &transcript("server", &self.cert, &nc, &ns));
        s.write_all(&ns).await?;
        s.write_all(proof.as_ref()).await?;
        s.flush().await?;

        let mut theirs = [0u8; 32];
        s.read_exact(&mut theirs).await.context("o cliente recusou o pareamento")?;
        // `verify` compara em tempo constante.
        hmac::verify(&key, &transcript("client", &self.cert, &nc, &ns), &theirs)
            .map_err(|_| anyhow::anyhow!("código de pareamento errado"))?;
        s.write_all(&[1]).await?;
        s.flush().await?;
        Ok(s)
    }
}

/// Lado cliente.
pub async fn connect(tcp: TcpStream, code: &str) -> Result<SecureStream> {
    let code = normalize_code(code)?;
    timeout(LIMIT, connect_inner(tcp, &code)).await.context("tempo esgotado no pareamento")?
}

async fn connect_inner(tcp: TcpStream, code: &str) -> Result<SecureStream> {
    let config = ClientConfig::builder_with_provider(Arc::new(provider::default_provider()))
        .with_protocol_versions(&[&TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PairedByCode))
        .with_no_client_auth();
    let name = ServerName::try_from("megazord")?;
    let tls = TlsConnector::from(Arc::new(config)).connect(name, tcp).await.context("TLS")?;
    let cert = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .context("servidor sem certificado")?
        .to_vec();
    let mut s = TlsStream::from(tls);

    let key = mac_key(code);
    let nc = random::<32>()?;
    s.write_all(&nc).await?;
    s.flush().await?;
    let mut ns = [0u8; 32];
    let mut theirs = [0u8; 32];
    s.read_exact(&mut ns).await?;
    s.read_exact(&mut theirs).await?;
    hmac::verify(&key, &transcript("server", &cert, &nc, &ns), &theirs)
        .map_err(|_| anyhow::anyhow!("o servidor não tem o mesmo código de pareamento"))?;
    let proof = hmac::sign(&key, &transcript("client", &cert, &nc, &ns));
    s.write_all(proof.as_ref()).await?;
    s.flush().await?;
    let mut ok = [0u8; 1];
    s.read_exact(&mut ok).await.context("o servidor recusou o pareamento")?;
    anyhow::ensure!(ok[0] == 1, "o servidor recusou o pareamento");
    Ok(s)
}

/// Aceita qualquer certificado (a identidade vem do código), mas exige que o
/// servidor prove, na assinatura do handshake, que tem a chave privada dele.
#[derive(Debug)]
struct PairedByCode;

impl ServerCertVerifier for PairedByCode {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(m, c, d, &provider::default_provider().signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(m, c, d, &provider::default_provider().signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider::default_provider().signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    async fn pair(server_code: &str, client_code: &str) -> (Result<SecureStream>, Result<SecureStream>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let acceptor = Acceptor::new(server_code).unwrap();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            acceptor.accept(tcp).await
        });
        let client = connect(TcpStream::connect(addr).await.unwrap(), client_code).await;
        (server.await.unwrap(), client)
    }

    #[tokio::test]
    async fn same_code_connects_and_talks() {
        let code = generate_code().unwrap();
        let (s, c) = pair(&code, &code.to_lowercase().replace('-', " ")).await;
        let (mut s, mut c) = (s.unwrap(), c.unwrap());
        crate::send(&mut c, &megazord_protocol::Message::Ping).await.unwrap();
        c.flush().await.unwrap();
        assert_eq!(crate::recv(&mut s).await.unwrap(), megazord_protocol::Message::Ping);
    }

    #[tokio::test]
    async fn wrong_code_is_rejected_on_both_sides() {
        let (s, c) = pair(&generate_code().unwrap(), &generate_code().unwrap()).await;
        assert!(s.is_err());
        assert!(c.is_err());
    }

    #[test]
    fn code_format() {
        let c = generate_code().unwrap();
        assert_eq!(c.len(), 19);
        assert_eq!(normalize_code(&c).unwrap(), c);
        assert!(normalize_code("ABC").is_err());
        assert!(normalize_code("0000-0000-0000-0000").is_err());
    }
}
