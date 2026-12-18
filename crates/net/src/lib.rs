//! Transporte: mensagens com prefixo de tamanho sobre TCP.
//! TODO: TLS, pareamento por código/QR, descoberta mDNS.

pub mod discovery;
pub mod secure;

use megazord_protocol::{decode, encode, Message};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub const DEFAULT_PORT: u16 = 24800;
const MAX_FRAME: u32 = 1 << 20;

pub async fn send<W: AsyncWrite + Unpin>(stream: &mut W, msg: &Message) -> anyhow::Result<()> {
    let bytes = encode(msg)?;
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    stream.flush().await?;
    Ok(())
}

pub async fn recv<R: AsyncRead + Unpin>(stream: &mut R) -> anyhow::Result<Message> {
    let len = stream.read_u32().await?;
    anyhow::ensure!(len <= MAX_FRAME, "frame grande demais");
    let mut buf = vec![0u8; len as usize];
    stream.read_exact(&mut buf).await?;
    Ok(decode(&buf)?)
}

// ---------------------------------------------------------------------------
// Handshake (Hello/Capabilities) e ping
// ---------------------------------------------------------------------------

use megazord_protocol::{Capabilities, ScreenInfo, PROTOCOL_VERSION};
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

/// O que o outro lado anunciou no `Hello`.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub name: String,
    pub screen: ScreenInfo,
    pub caps: Capabilities,
}

pub fn make_hello(name: impl Into<String>, screen: ScreenInfo, caps: Capabilities) -> Message {
    Message::Hello { version: PROTOCOL_VERSION, name: name.into(), screen, caps }
}

async fn recv_hello<S: AsyncRead + Unpin>(stream: &mut S) -> anyhow::Result<Peer> {
    match timeout(Duration::from_secs(5), recv(stream)).await?? {
        Message::Hello { version, name, screen, caps } => {
            anyhow::ensure!(
                version == PROTOCOL_VERSION,
                "versão do protocolo incompatível (local {PROTOCOL_VERSION}, remota {version})"
            );
            Ok(Peer { name, screen, caps })
        }
        other => anyhow::bail!("esperava Hello, recebi {other:?}"),
    }
}

/// Lado que aceitou a conexão (servidor): lê o Hello do cliente e responde o seu.
pub async fn server_handshake<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, ours: &Message) -> anyhow::Result<Peer> {
    let peer = recv_hello(stream).await?;
    send(stream, ours).await?;
    Ok(peer)
}

/// Lado que conectou (cliente): envia o Hello e lê o do servidor.
pub async fn client_handshake<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, ours: &Message) -> anyhow::Result<Peer> {
    send(stream, ours).await?;
    recv_hello(stream).await
}

/// Servidor: envia `Ping` a cada `interval` e mede o tempo até o `Pong`.
/// Retorna erro se o cliente cair ou não responder em 5 s.
/// `count = None` roda para sempre.
pub async fn run_pings<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    interval: Duration,
    count: Option<u32>,
    mut on_rtt: impl FnMut(Duration),
) -> anyhow::Result<()> {
    let mut n = 0;
    while count.map_or(true, |c| n < c) {
        let t0 = Instant::now();
        send(stream, &Message::Ping).await?;
        match timeout(Duration::from_secs(5), recv(stream)).await?? {
            Message::Pong => on_rtt(t0.elapsed()),
            other => anyhow::bail!("esperava Pong, recebi {other:?}"),
        }
        n += 1;
        sleep(interval).await;
    }
    Ok(())
}

/// Cliente: responde `Ping` com `Pong` até a conexão fechar.
pub async fn answer_pings<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) -> anyhow::Result<()> {
    loop {
        match recv(stream).await? {
            Message::Ping => send(stream, &Message::Pong).await?,
            other => eprintln!("[net] mensagem ignorada: {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn caps(real_cursor: bool) -> Capabilities {
        Capabilities { real_cursor, keyboard: true, scroll: true, clipboard: false }
    }

    #[tokio::test]
    async fn handshake_and_ping() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let screen = ScreenInfo { width: 1920, height: 1080 };

        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let ours = make_hello("srv", screen, caps(true));
            let peer = server_handshake(&mut s, &ours).await.unwrap();
            let mut rtts = 0;
            run_pings(&mut s, Duration::from_millis(1), Some(3), |_| rtts += 1).await.unwrap();
            (peer, rtts)
        });

        let mut c = TcpStream::connect(addr).await.unwrap();
        let ours = make_hello("cli", ScreenInfo { width: 1080, height: 2400 }, caps(false));
        let peer = client_handshake(&mut c, &ours).await.unwrap();
        assert_eq!(peer.name, "srv");
        assert!(peer.caps.real_cursor);
        // O servidor fecha após 3 pings; o cliente termina com erro de EOF.
        assert!(answer_pings(&mut c).await.is_err());

        let (seen, rtts) = server.await.unwrap();
        assert_eq!(seen.name, "cli");
        assert_eq!(seen.screen.height, 2400);
        assert_eq!(rtts, 3);
    }

    #[tokio::test]
    async fn rejects_wrong_version() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let ours = make_hello("srv", ScreenInfo { width: 1, height: 1 }, caps(true));
            server_handshake(&mut s, &ours).await
        });
        let mut c = TcpStream::connect(addr).await.unwrap();
        let bad = Message::Hello {
            version: PROTOCOL_VERSION + 1,
            name: "x".into(),
            screen: ScreenInfo { width: 1, height: 1 },
            caps: caps(false),
        };
        send(&mut c, &bad).await.unwrap();
        assert!(server.await.unwrap().is_err());
    }
}
