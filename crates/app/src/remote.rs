//! Tarefa 1.4: passagem pela borda. O servidor (PC com mouse/teclado físicos)
//! alterna o foco entre Local e Remoto; o cliente injeta o que recebe.
//!
//! Fluxo:
//! 1. Foco local: o cursor empurra a borda do lado do cliente → `Enter` ao cliente,
//!    cursor local estacionado no centro e todo input suprimido e encaminhado.
//! 2. No cliente, o cursor empurra a borda de entrada → `Leave{pos}` ao servidor,
//!    que devolve o foco e posiciona o cursor na borda correspondente.
//! 3. Ctrl+Alt+Pause no servidor devolve o foco à força.

use crate::config::Config;
use crate::{local_hello, screen_size};
use anyhow::Result;
use megazord_capture::{cursor_pos, warp_cursor, Capture, PlatformCapture};
use megazord_inject::{Injector, PlatformInjector};
use megazord_net::discovery::{advertise, find_server};
use megazord_net::secure::{self, Acceptor, SecureStream};
use megazord_net::{client_handshake, recv, send, server_handshake};
use megazord_protocol::{Edge, InputEvent, Message, MouseButton};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

// ---------------------------------------------------------------------------
// Geometria (pura, testável)
// ---------------------------------------------------------------------------

pub fn opposite(e: Edge) -> Edge {
    match e {
        Edge::Left => Edge::Right,
        Edge::Right => Edge::Left,
        Edge::Top => Edge::Bottom,
        Edge::Bottom => Edge::Top,
    }
}

/// O cursor já está na borda `edge` e o movimento `(dx, dy)` o empurra para fora?
pub fn crosses(edge: Edge, x: i32, y: i32, dx: i32, dy: i32, w: i32, h: i32) -> bool {
    match edge {
        Edge::Left => x <= 0 && dx < 0,
        Edge::Right => x >= w - 1 && dx > 0,
        Edge::Top => y <= 0 && dy < 0,
        Edge::Bottom => y >= h - 1 && dy > 0,
    }
}

/// Posição normalizada (0.0..1.0) ao longo da borda.
pub fn edge_pos(edge: Edge, x: i32, y: i32, w: i32, h: i32) -> f32 {
    let (v, len) = match edge {
        Edge::Left | Edge::Right => (y, h),
        Edge::Top | Edge::Bottom => (x, w),
    };
    (v as f32 / (len - 1).max(1) as f32).clamp(0.0, 1.0)
}

/// Ponto (um pouco para dentro da tela) na borda `edge`, na posição normalizada `pos`.
pub fn edge_point(edge: Edge, pos: f32, w: i32, h: i32) -> (i32, i32) {
    let along = |len: i32| (pos.clamp(0.0, 1.0) * (len - 1) as f32) as i32;
    match edge {
        Edge::Left => (2, along(h)),
        Edge::Right => (w - 3, along(h)),
        Edge::Top => (along(w), 2),
        Edge::Bottom => (along(w), h - 3),
    }
}

// ---------------------------------------------------------------------------
// Clipboard (sincronizado na troca de foco, só texto)
// ---------------------------------------------------------------------------

const MAX_CLIP: usize = 512 * 1024;

/// Texto do clipboard local se mudou desde a última sincronização.
async fn clip_changed(last: &mut Option<String>) -> Option<String> {
    let t = tokio::task::spawn_blocking(megazord_clipboard::get_text).await.ok()??;
    if t.is_empty() || t.len() > MAX_CLIP || last.as_deref() == Some(t.as_str()) {
        return None;
    }
    *last = Some(t.clone());
    Some(t)
}

/// Aplica no clipboard local um texto recebido do outro PC.
async fn clip_apply(text: String, last: &mut Option<String>) {
    if text.len() > MAX_CLIP {
        return;
    }
    *last = Some(text.clone());
    let _ = tokio::task::spawn_blocking(move || megazord_clipboard::set_text(&text)).await;
}

// ---------------------------------------------------------------------------
// Servidor
// ---------------------------------------------------------------------------

struct Shared {
    remote: bool,
    tx: Option<UnboundedSender<Message>>,
    /// Lado da tela local onde o cliente está.
    edge: Edge,
    w: i32,
    h: i32,
}

type SharedRef = Arc<Mutex<Shared>>;

fn lock(s: &SharedRef) -> MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    /// Devolve o foco ao local e posiciona o cursor na borda do cliente.
    fn go_local(&mut self, pos: f32) {
        self.remote = false;
        let (x, y) = edge_point(self.edge, pos, self.w, self.h);
        warp_cursor(x, y);
    }
}

/// Roda na thread dos hooks: precisa ser rápido. Retorna `true` para suprimir.
fn on_event(shared: &SharedRef, ev: &InputEvent) -> bool {
    let mut s = lock(shared);
    if !s.remote {
        if let (Some(tx), InputEvent::MouseMove { dx, dy }) = (&s.tx, ev) {
            let (x, y) = cursor_pos();
            if crosses(s.edge, x, y, *dx, *dy, s.w, s.h) {
                let enter = Message::Enter {
                    edge: opposite(s.edge),
                    pos: edge_pos(s.edge, x, y, s.w, s.h),
                };
                if tx.send(enter).is_ok() {
                    s.remote = true;
                    warp_cursor(s.w / 2, s.h / 2);
                    println!("[servidor] foco → cliente");
                    return true;
                }
            }
        }
        return false;
    }
    match &s.tx {
        Some(tx) if tx.send(Message::Input { event: ev.clone() }).is_ok() => true,
        _ => {
            s.go_local(0.5); // cliente sumiu: não deixa o usuário preso
            false
        }
    }
}

pub async fn run_server(cfg: &Config, edge: Edge, code: &str) -> Result<()> {
    let acceptor = Acceptor::new(code)?;
    let screen = screen_size();
    let shared: SharedRef = Arc::new(Mutex::new(Shared {
        remote: false,
        tx: None,
        edge,
        w: screen.width as i32,
        h: screen.height as i32,
    }));

    let (for_emergency, for_events) = (shared.clone(), shared.clone());
    let mut cap = PlatformCapture::default().with_emergency(move || {
        let mut s = lock(&for_emergency);
        if s.remote {
            if let Some(tx) = &s.tx {
                let _ = tx.send(Message::Leave { pos: 0.5 });
            }
            s.go_local(0.5);
            println!("[servidor] EMERGÊNCIA: foco devolvido ao local");
        }
    });
    cap.start(Box::new(move |ev| on_event(&for_events, ev)))?;

    let listener = TcpListener::bind(("0.0.0.0", cfg.port)).await?;
    println!(
        "[servidor] porta {}, cliente à {edge:?}. Emergência: Ctrl+Alt+Pause.",
        cfg.port
    );
    let ours = local_hello(cfg.name.as_deref());
    // Sem mDNS o servidor continua funcionando; o cliente só precisa do IP.
    let _advert = match &ours {
        Message::Hello { name, .. } => match advertise(name, cfg.port) {
            Ok(d) => Some(d),
            Err(e) => {
                println!("[servidor] descoberta automática indisponível: {e:#}");
                None
            }
        },
        _ => None,
    };
    loop {
        let (tcp, addr) = listener.accept().await?;
        let _ = tcp.set_nodelay(true);
        let mut stream = match acceptor.accept(tcp).await {
            Ok(s) => s,
            Err(e) => {
                println!("[servidor] {addr} recusado: {e:#}");
                continue;
            }
        };
        match server_handshake(&mut stream, &ours).await {
            Ok(peer) => {
                println!("[servidor] {addr} conectou: {} {}x{}", peer.name, peer.screen.width, peer.screen.height);
                let r = session(stream, &shared).await;
                println!("[servidor] {} desconectou: {r}", peer.name);
            }
            Err(e) => println!("[servidor] handshake com {addr} falhou: {e:#}"),
        }
    }
}

/// Uma conexão ativa. Retorna o motivo do fim.
async fn session(stream: SecureStream, shared: &SharedRef) -> String {
    let (mut rd, mut wr) = tokio::io::split(stream);

    // Leitura em task própria: `recv` não é seguro para cancelamento dentro de select!.
    let (in_tx, mut in_rx) = unbounded_channel::<Message>();
    let reader = tokio::spawn(async move {
        while let Ok(m) = recv(&mut rd).await {
            if in_tx.send(m).is_err() {
                break;
            }
        }
    });

    let (out_tx, mut out_rx) = unbounded_channel::<Message>();
    {
        let mut s = lock(shared);
        s.tx = Some(out_tx.clone());
        s.remote = false;
    }

    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut last_rx = Instant::now();
    let mut last_clip: Option<String> = None;
    let reason = loop {
        tokio::select! {
            Some(m) = out_rx.recv() => {
                // Antes de dar o foco ao cliente, manda o clipboard se mudou.
                if matches!(m, Message::Enter { .. }) {
                    if let Some(t) = clip_changed(&mut last_clip).await {
                        let _ = send(&mut wr, &Message::Clipboard { text: t }).await;
                    }
                }
                if let Err(e) = send(&mut wr, &m).await { break format!("erro ao enviar: {e}"); }
            }
            m = in_rx.recv() => match m {
                None => break "conexão fechada".to_string(),
                Some(Message::Leave { pos }) => {
                    last_rx = Instant::now();
                    let mut s = lock(shared);
                    if s.remote {
                        s.go_local(pos);
                        println!("[servidor] foco → local");
                    }
                }
                Some(Message::Clipboard { text: t }) => {
                    last_rx = Instant::now();
                    clip_apply(t, &mut last_clip).await;
                }
                Some(_) => last_rx = Instant::now(),
            },
            _ = tick.tick() => {
                if last_rx.elapsed() > Duration::from_secs(6) { break "sem resposta (timeout)".to_string(); }
                if let Err(e) = send(&mut wr, &Message::Ping).await { break format!("erro ao enviar: {e}"); }
            }
        }
    };

    {
        let mut s = lock(shared);
        s.tx = None;
        if s.remote {
            s.go_local(0.5);
        }
    }
    reader.abort();
    reason
}

// ---------------------------------------------------------------------------
// Cliente
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Held {
    keys: Vec<u32>,
    buttons: Vec<MouseButton>,
}

impl Held {
    fn track(&mut self, ev: &InputEvent) {
        match *ev {
            InputEvent::Key { code, pressed: true } if !self.keys.contains(&code) => self.keys.push(code),
            InputEvent::Key { code, pressed: false } => self.keys.retain(|k| *k != code),
            InputEvent::MouseButton { button, pressed: true } if !self.buttons.contains(&button) => {
                self.buttons.push(button)
            }
            InputEvent::MouseButton { button, pressed: false } => self.buttons.retain(|b| *b != button),
            _ => {}
        }
    }

    /// Solta tudo que ficou pressionado (para não travar teclas ao trocar de foco).
    fn release(&mut self, inj: &mut PlatformInjector) {
        for code in self.keys.drain(..) {
            let _ = inj.inject(&InputEvent::Key { code, pressed: false });
        }
        for button in self.buttons.drain(..) {
            let _ = inj.inject(&InputEvent::MouseButton { button, pressed: false });
        }
    }
}

/// Conecta no IP informado ou, sem ele, no servidor anunciado na rede.
async fn connect(cfg: &Config, host: Option<&str>) -> Result<TcpStream> {
    if let Some(host) = host {
        println!("[cliente] conectando em {host}:{}...", cfg.port);
        return Ok(TcpStream::connect((host, cfg.port)).await?);
    }
    println!("[cliente] procurando o servidor na rede...");
    let found = tokio::task::spawn_blocking(|| find_server(Duration::from_secs(10))).await??;
    for addr in &found.addrs {
        println!("[cliente] tentando {} em {addr}...", found.name);
        if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(addr)).await {
            return Ok(s);
        }
    }
    anyhow::bail!("encontrei {} mas não consegui conectar (firewall?)", found.name)
}

pub async fn run_client(cfg: &Config, host: Option<&str>, code: &str) -> Result<()> {
    let tcp = connect(cfg, host).await?;
    let _ = tcp.set_nodelay(true);
    let mut stream = secure::connect(tcp, code).await?;
    let peer = client_handshake(&mut stream, &local_hello(cfg.name.as_deref())).await?;
    println!("[cliente] conectado a {} {}x{}", peer.name, peer.screen.width, peer.screen.height);

    let screen = screen_size();
    let (w, h) = (screen.width as i32, screen.height as i32);
    let mut inj = PlatformInjector::default();
    let mut held = Held::default();
    let mut active: Option<Edge> = None;
    let mut last_clip: Option<String> = None;

    loop {
        match recv(&mut stream).await? {
            Message::Ping => send(&mut stream, &Message::Pong).await?,
            Message::Enter { edge, pos } => {
                held.release(&mut inj);
                let (x, y) = edge_point(edge, pos, w, h);
                warp_cursor(x, y);
                active = Some(edge);
                println!("[cliente] foco recebido ({edge:?}, {pos:.2})");
            }
            Message::Leave { .. } => {
                held.release(&mut inj);
                active = None;
                println!("[cliente] foco devolvido pelo servidor");
            }
            Message::Clipboard { text: t } => clip_apply(t, &mut last_clip).await,
            Message::Input { event: ev } => {
                let Some(edge) = active else { continue };
                if let InputEvent::MouseMove { dx, dy } = ev {
                    let (x, y) = cursor_pos();
                    if crosses(edge, x, y, dx, dy, w, h) {
                        held.release(&mut inj);
                        active = None;
                        if let Some(t) = clip_changed(&mut last_clip).await {
                            send(&mut stream, &Message::Clipboard { text: t }).await?;
                        }
                        send(&mut stream, &Message::Leave { pos: edge_pos(edge, x, y, w, h) }).await?;
                        println!("[cliente] foco → servidor");
                        continue;
                    }
                }
                held.track(&ev);
                if let Err(e) = inj.inject(&ev) {
                    eprintln!("[cliente] injeção falhou: {e:#}");
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_needs_edge_and_outward_motion() {
        let (w, h) = (1366, 768);
        assert!(crosses(Edge::Right, 1365, 300, 4, 0, w, h));
        assert!(!crosses(Edge::Right, 1365, 300, -4, 0, w, h)); // voltando
        assert!(!crosses(Edge::Right, 1000, 300, 4, 0, w, h)); // longe da borda
        assert!(crosses(Edge::Left, 0, 10, -1, 0, w, h));
        assert!(crosses(Edge::Top, 50, 0, 0, -2, w, h));
        assert!(crosses(Edge::Bottom, 50, 767, 0, 2, w, h));
    }

    #[test]
    fn edge_position_roundtrip() {
        let (w, h) = (1366, 768);
        assert_eq!(edge_pos(Edge::Right, 1365, 0, w, h), 0.0);
        assert_eq!(edge_pos(Edge::Right, 1365, 767, w, h), 1.0);
        let p = edge_pos(Edge::Right, 1365, 383, w, h);
        assert!((p - 0.5).abs() < 0.01);
        // Entrar no cliente (1920x1080) na mesma altura relativa:
        let (x, y) = edge_point(Edge::Left, p, 1920, 1080);
        assert_eq!(x, 2);
        assert!((y - 540).abs() <= 2);
        assert_eq!(edge_point(Edge::Right, 0.0, w, h), (w - 3, 0));
    }

    #[test]
    fn opposite_edges() {
        assert_eq!(opposite(Edge::Right), Edge::Left);
        assert_eq!(opposite(Edge::Top), Edge::Bottom);
    }
}
