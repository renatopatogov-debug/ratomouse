//! Executável único: `megazord server`, `megazord client <ip>` ou `megazord inject-test`.

mod config;
#[cfg(windows)]
mod files;
mod pairing;
#[cfg(windows)]
mod remote;

use megazord_net::make_hello;
use megazord_protocol::{Capabilities, Edge, Message, ScreenInfo};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let config_path = config::default_path()?;
    match args.get(1).map(String::as_str) {
        Some("config") => {
            let created = config::init(&config_path)?;
            let what = if created { "criado" } else { "já existe" };
            println!("{what}: {}", config_path.display());
        }
        Some("pair") => match args.get(2..).map(|a| a.join(" ")) {
            Some(code) if !code.is_empty() => {
                pairing::save(&code)?;
                println!("pareado: código salvo em {}", pairing::path()?.display());
            }
            _ => println!("código deste PC: {}\nNo outro PC: megazord pair <código>", pairing::load_or_create()?),
        },
        #[cfg(windows)]
        Some("server") => {
            let cfg = config::Config::load(&config_path)?;
            let edge = match args.get(2).map(String::as_str) {
                None => cfg.client_side,
                Some("right") | Some("direita") => Edge::Right,
                Some("left") | Some("esquerda") => Edge::Left,
                Some("top") | Some("cima") => Edge::Top,
                Some("bottom") | Some("baixo") => Edge::Bottom,
                Some(o) => anyhow::bail!("lado inválido: {o} (use left, right, top ou bottom)"),
            };
            let code = pairing::load_or_create()?;
            println!("[servidor] código de pareamento: {code}");
            remote::run_server(&cfg, edge, &code).await?
        }
        #[cfg(windows)]
        Some("client") => {
            let cfg = config::Config::load(&config_path)?;
            // Sem IP (argumento ou arquivo), o servidor é procurado na rede.
            let host = args.get(2).cloned().or_else(|| cfg.server_ip.clone());
            let code = pairing::load()?;
            remote::run_client(&cfg, host.as_deref(), &code).await?
        }
        #[cfg(windows)]
        Some("inject-test") => inject_test()?,
        #[cfg(windows)]
        Some("capture-test") => capture_test(args.get(2).map(String::as_str) == Some("--block"))?,
        _ => println!(
            "uso: megazord config | pair [código] | server [left|right|top|bottom] | client [ip] | inject-test | capture-test [--block]"
        ),
    }
    Ok(())
}

/// Tarefa 1.2: imprime os eventos capturados. Com `--block`, suprime todos
/// (mouse e teclado ficam mortos no PC). Saída: Ctrl+Alt+Pause, ou 20 s.
#[cfg(windows)]
fn capture_test(block: bool) -> anyhow::Result<()> {
    use megazord_capture::{Capture, PlatformCapture};
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let blocking = Arc::new(AtomicBool::new(block));
    let quit = Arc::new(AtomicBool::new(false));

    let (b, q) = (blocking.clone(), quit.clone());
    let mut cap = PlatformCapture::default().with_emergency(move || {
        b.store(false, SeqCst);
        q.store(true, SeqCst);
    });
    let b = blocking.clone();
    cap.start(Box::new(move |ev| {
        println!("{ev:?}");
        b.load(SeqCst)
    }))?;

    println!(
        "Capturando{} por até 20s. Emergência/saída: Ctrl+Alt+Pause.",
        if block { " e BLOQUEANDO tudo" } else { "" }
    );
    let start = Instant::now();
    while !quit.load(SeqCst) && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    cap.stop();
    println!("captura encerrada.");
    Ok(())
}

/// Tarefa 1.1: move o cursor em um quadrado, rola e digita "hello".
/// Os scancodes digitam na janela em foco (abra o Bloco de Notas antes).
#[cfg(windows)]
fn inject_test() -> anyhow::Result<()> {
    use megazord_inject::{Injector, PlatformInjector};
    use megazord_protocol::InputEvent;
    use std::{thread::sleep, time::Duration};

    println!("Abra o Bloco de Notas e deixe em foco. Começando em 5 segundos...");
    sleep(Duration::from_secs(5));

    let mut inj = PlatformInjector::default();
    let pause = || sleep(Duration::from_millis(8));

    // Quadrado de 200px: direita, baixo, esquerda, cima (passos de 5px).
    for (dx, dy) in [(5, 0), (0, 5), (-5, 0), (0, -5)] {
        for _ in 0..40 {
            inj.inject(&InputEvent::MouseMove { dx, dy })?;
            pause();
        }
    }

    inj.inject(&InputEvent::Scroll { dx: 0, dy: -120 })?;

    // h e l l o (scancodes set 1)
    for code in [0x23u32, 0x12, 0x26, 0x26, 0x18] {
        inj.inject(&InputEvent::Key { code, pressed: true })?;
        inj.inject(&InputEvent::Key { code, pressed: false })?;
        sleep(Duration::from_millis(60));
    }
    println!("ok: cursor movido, scroll enviado e \"hello\" digitado.");
    Ok(())
}

pub(crate) fn local_hello(name: Option<&str>) -> Message {
    let name = name.map(str::to_string).unwrap_or_else(|| {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "megazord".into())
    });
    let caps = Capabilities { real_cursor: true, keyboard: true, scroll: true, clipboard: true };
    make_hello(name, screen_size(), caps)
}

#[cfg(windows)]
pub(crate) fn screen_size() -> ScreenInfo {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    ScreenInfo { width: w as u32, height: h as u32 }
}

#[cfg(not(windows))]
fn screen_size() -> ScreenInfo {
    ScreenInfo { width: 0, height: 0 }
}
