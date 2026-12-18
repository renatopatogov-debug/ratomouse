//! Descoberta do servidor na rede local por mDNS (o Android lê com `NsdManager`).

use anyhow::{Context, Result};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

pub const SERVICE_TYPE: &str = "_megazord._tcp.local.";

/// Servidor encontrado: um PC pode ter vários endereços (Wi-Fi, adaptadores virtuais).
#[derive(Debug, Clone)]
pub struct Found {
    pub name: String,
    pub addrs: Vec<SocketAddr>,
}

/// Descarta endereços que não servem para conectar de outro PC.
fn usable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified(),
        IpAddr::V6(_) => false, // o servidor escuta só em IPv4
    }
}

/// Anuncia o servidor. O anúncio dura enquanto o valor retornado existir.
pub fn advertise(name: &str, port: u16) -> Result<ServiceDaemon> {
    let mdns = ServiceDaemon::new().context("mDNS")?;
    let host = format!("{name}.local.");
    let info = ServiceInfo::new(SERVICE_TYPE, name, &host, "", port, None)
        .context("registro mDNS")?
        .enable_addr_auto();
    mdns.register(info).context("registro mDNS")?;
    Ok(mdns)
}

/// Procura o primeiro servidor na rede (bloqueia até `timeout`).
pub fn find_server(timeout: Duration) -> Result<Found> {
    let mdns = ServiceDaemon::new().context("mDNS")?;
    let events = mdns.browse(SERVICE_TYPE).context("busca mDNS")?;
    let deadline = Instant::now() + timeout;
    let found = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let mut addrs: Vec<SocketAddr> = info
                    .get_addresses()
                    .iter()
                    .map(|a| SocketAddr::new(IpAddr::from(*a), info.get_port()))
                    .filter(|s| usable(&s.ip()))
                    .collect();
                if addrs.is_empty() {
                    continue;
                }
                addrs.sort();
                let name = info.get_fullname().split('.').next().unwrap_or("?").to_string();
                break Some(Found { name, addrs });
            }
            Ok(_) => {}
            Err(_) => break None,
        }
    };
    let _ = mdns.shutdown();
    found.context("nenhum servidor encontrado na rede (está rodando? o firewall liberou?)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_unusable_addresses() {
        let ok = |s: &str| usable(&s.parse().unwrap());
        assert!(ok("192.168.15.11"));
        assert!(!ok("127.0.0.1"));
        assert!(!ok("169.254.3.4"));
        assert!(!ok("::1"));
    }

    /// Depende da rede/firewall da máquina: `cargo test -p megazord-net -- --ignored`.
    #[test]
    #[ignore]
    fn finds_own_advertisement() {
        let _server = advertise("megazord-teste", 24999).unwrap();
        let found = find_server(Duration::from_secs(10)).unwrap();
        println!("{found:?}");
        assert!(found.addrs.iter().any(|a| a.port() == 24999));
    }
}
