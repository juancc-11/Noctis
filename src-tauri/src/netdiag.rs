//! Diagnóstico de red desde el equipo cliente (acciones 14 y 15) e interpretación de la
//! configuración de red remota (acción 13).
//!
//! Estados de red: una respuesta prueba que el equipo está accesible; la ausencia de
//! respuesta NO prueba que esté apagado (puede bloquear ICMP o filtrar el puerto).

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::store::Platform;

// ---------------------------------------------------------------- Destinos autorizados

/// Solo destinos de la red local del laboratorio (privadas, enlace local o bucle local).
pub fn is_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

/// Resuelve una dirección validada a IPv4 (los equipos del laboratorio usan IPv4).
pub async fn resolve_ipv4(host: &str) -> Result<Ipv4Addr, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => Ok(v4),
            IpAddr::V6(_) => Err("Las pruebas de conectividad usan IPv4; registra la dirección IPv4 del equipo.".into()),
        };
    }
    let addrs = tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, 0)))
        .await
        .map_err(|_| format!("No se pudo resolver «{host}» a tiempo (sin DNS en la LAN). Usa la IP."))?
        .map_err(|e| format!("No se pudo resolver «{host}»: {e}. Usa la IP del equipo."))?;
    addrs
        .filter_map(|a| match a.ip() {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })
        .next()
        .ok_or_else(|| format!("«{host}» no tiene dirección IPv4."))
}

// ---------------------------------------------------------------- Puertos TCP (acción 15)

/// Tiempo de espera mínimo para pruebas TCP. Windows reintenta el SYN tras un RST durante
/// ~2 s antes de informar "conexión rechazada"; con menos tiempo un rechazo parecería
/// "sin respuesta". Linux informa el rechazo de inmediato.
pub const MIN_TCP_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PortState {
    /// El equipo completó la conexión TCP: hay un servicio escuchando.
    Aceptada,
    /// El equipo respondió con RST: alcanzable, pero nada escucha en ese puerto.
    Rechazada,
    /// Sin respuesta dentro del tiempo de espera (filtrado o inaccesible): indeterminado.
    SinRespuesta,
    /// Error de red local (sin ruta, red inalcanzable): indeterminado.
    Inalcanzable,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpProbe {
    pub estado: PortState,
    /// Tiempo hasta la respuesta (aceptada o rechazada), en milisegundos.
    pub tiempo_ms: Option<f64>,
    pub detalle: Option<String>,
}

pub async fn tcp_probe(ip: Ipv4Addr, port: u16, timeout: Duration) -> TcpProbe {
    let start = Instant::now();
    let result = tokio::time::timeout(timeout, tokio::net::TcpStream::connect((ip, port))).await;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    match result {
        Ok(Ok(stream)) => {
            drop(stream);
            TcpProbe { estado: PortState::Aceptada, tiempo_ms: Some(ms), detalle: None }
        }
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            TcpProbe { estado: PortState::Rechazada, tiempo_ms: Some(ms), detalle: None }
        }
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::TimedOut => {
            TcpProbe { estado: PortState::SinRespuesta, tiempo_ms: None, detalle: Some(e.to_string()) }
        }
        Ok(Err(e)) => TcpProbe { estado: PortState::Inalcanzable, tiempo_ms: None, detalle: Some(e.to_string()) },
        Err(_) => TcpProbe {
            estado: PortState::SinRespuesta,
            tiempo_ms: None,
            detalle: Some(format!("sin respuesta en {:.1} s", timeout.as_secs_f64())),
        },
    }
}

// ---------------------------------------------------------------- ICMP (acción 14)

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IcmpProbe {
    pub respondio: bool,
    pub tiempo_ms: Option<f64>,
    pub detalle: Option<String>,
}

/// Eco ICMP con IcmpSendEcho (iphlpapi): no requiere privilegios de administrador.
#[cfg(windows)]
pub async fn icmp_probe(ip: Ipv4Addr, timeout: Duration) -> IcmpProbe {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::NetworkManagement::IpHelper::{IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY};

    let timeout_ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX).max(1);
    let task = tokio::task::spawn_blocking(move || {
        const PAYLOAD: &[u8; 32] = b"Noctis-diagnostico-LAN-eco-ICMP!";
        // ICMP_ECHO_REPLY + datos + 8 bytes de margen para un mensaje de error ICMP.
        let mut buffer = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + PAYLOAD.len() + 8 + 64];
        // SAFETY: llamadas FFI con un búfer propio del tamaño exigido por la API; el handle se cierra siempre.
        unsafe {
            let handle = IcmpCreateFile();
            if handle == INVALID_HANDLE_VALUE {
                return IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some("No se pudo abrir el canal ICMP del sistema.".into()) };
            }
            let count = IcmpSendEcho(
                handle,
                u32::from_ne_bytes(ip.octets()),
                PAYLOAD.as_ptr().cast(),
                PAYLOAD.len() as u16,
                std::ptr::null(),
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                timeout_ms,
            );
            IcmpCloseHandle(handle);
            if count == 0 {
                return IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some("sin respuesta al eco ICMP".into()) };
            }
            let reply = std::ptr::read_unaligned(buffer.as_ptr().cast::<ICMP_ECHO_REPLY>());
            match reply.Status {
                0 => IcmpProbe { respondio: true, tiempo_ms: Some(f64::from(reply.RoundTripTime)), detalle: None },
                11003 => IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some("host de destino inaccesible (informado por la red)".into()) },
                11010 => IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some("tiempo de espera agotado".into()) },
                code => IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some(format!("estado ICMP {code}")) },
            }
        }
    });
    task.await.unwrap_or(IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some("La prueba ICMP no terminó.".into()) })
}

/// Linux/macOS: utilidad `ping` del sistema con salida en inglés (LC_ALL=C) para interpretarla.
#[cfg(not(windows))]
pub async fn icmp_probe(ip: Ipv4Addr, timeout: Duration) -> IcmpProbe {
    let secs = timeout.as_secs().max(1).to_string();
    let output = tokio::process::Command::new("ping")
        .args(["-c", "1", "-W", &secs, "-n", &ip.to_string()])
        .env("LC_ALL", "C")
        .output()
        .await;
    match output {
        Err(e) => IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some(format!("No se pudo ejecutar ping: {e}")) },
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let time = text
                .split("time=")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|v| v.parse::<f64>().ok());
            match (out.status.code(), time) {
                (Some(0), Some(t)) => IcmpProbe { respondio: true, tiempo_ms: Some(t), detalle: None },
                (Some(1), _) => IcmpProbe { respondio: false, tiempo_ms: None, detalle: Some("sin respuesta al eco ICMP".into()) },
                _ => IcmpProbe {
                    respondio: false,
                    tiempo_ms: None,
                    detalle: Some(String::from_utf8_lossy(&out.stderr).trim().to_string()).filter(|s| !s.is_empty()),
                },
            }
        }
    }
}

// ---------------------------------------------------------------- Configuración remota (acción 13)

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpEntry {
    pub ip: String,
    pub prefijo: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetInterface {
    pub nombre: String,
    pub descripcion: Option<String>,
    pub estado: Option<String>,
    pub tipo: Option<String>,
    pub mac: Option<String>,
    pub ipv4: Vec<IpEntry>,
    pub ipv6: Vec<IpEntry>,
    pub puertas: Vec<String>,
    pub dns: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConfig {
    pub interfaces: Vec<NetInterface>,
    /// Servidores DNS globales (Linux sin systemd-resolved: /etc/resolv.conf).
    pub dns_global: Vec<String>,
}

fn section<'a>(stdout: &'a str, name: &str) -> &'a str {
    let marker = format!("#{name}\n");
    let Some(start) = stdout.replace("\r\n", "\n").find(&marker).map(|i| i + marker.len()) else { return "" };
    let rest = &stdout[start..];
    let end = rest.find("\n#").map(|i| i + 1).unwrap_or(rest.len());
    rest[..end].trim()
}

pub fn parse_network(platform: Platform, stdout: &str) -> Result<NetworkConfig, String> {
    match platform {
        Platform::Linux => {
            #[derive(Deserialize)]
            struct AddrInfo {
                family: String,
                local: Option<String>,
                prefixlen: Option<u8>,
            }
            #[derive(Deserialize)]
            struct Link {
                ifname: String,
                operstate: Option<String>,
                link_type: Option<String>,
                address: Option<String>,
                #[serde(default)]
                addr_info: Vec<AddrInfo>,
            }
            #[derive(Deserialize)]
            struct Route {
                gateway: Option<String>,
                dev: Option<String>,
            }
            let links: Vec<Link> = serde_json::from_str(section(stdout, "ADDR")).map_err(|e| format!("Salida de «ip -j addr» no reconocida: {e}"))?;
            let mut routes: Vec<Route> = serde_json::from_str(section(stdout, "ROUTE")).unwrap_or_default();
            routes.extend(serde_json::from_str::<Vec<Route>>(section(stdout, "ROUTE6")).unwrap_or_default());

            // DNS: `resolvectl dns` (por interfaz) o líneas `nameserver` de resolv.conf (globales).
            let mut dns_global = Vec::new();
            let mut dns_link: std::collections::HashMap<String, Vec<String>> = Default::default();
            for line in section(stdout, "DNS").lines() {
                let line = line.trim();
                if let Some(ns) = line.strip_prefix("nameserver") {
                    dns_global.extend(ns.split_whitespace().map(str::to_string));
                } else if let Some(rest) = line.strip_prefix("Global:") {
                    dns_global.extend(rest.split_whitespace().map(str::to_string));
                } else if let (Some(open), Some(close)) = (line.find('('), line.find("):")) {
                    let ifname = line[open + 1..close].to_string();
                    dns_link.entry(ifname).or_default().extend(line[close + 2..].split_whitespace().map(str::to_string));
                }
            }

            let interfaces = links
                .into_iter()
                .map(|l| {
                    let entries = |fam: &str| {
                        l.addr_info
                            .iter()
                            .filter(|a| a.family == fam)
                            .filter_map(|a| Some(IpEntry { ip: a.local.clone()?, prefijo: a.prefixlen }))
                            .collect::<Vec<_>>()
                    };
                    NetInterface {
                        puertas: routes
                            .iter()
                            .filter(|r| r.dev.as_deref() == Some(l.ifname.as_str()))
                            .filter_map(|r| r.gateway.clone())
                            .collect(),
                        dns: dns_link.get(&l.ifname).cloned().unwrap_or_default(),
                        ipv4: entries("inet"),
                        ipv6: entries("inet6"),
                        mac: l.address.filter(|m| m != "00:00:00:00:00:00"),
                        estado: l.operstate.filter(|s| !s.is_empty()),
                        tipo: l.link_type,
                        descripcion: None,
                        nombre: l.ifname,
                    }
                })
                .collect();
            Ok(NetworkConfig { interfaces, dns_global })
        }
        Platform::Windows => {
            #[derive(Deserialize)]
            struct WAddr {
                ip: String,
                prefijo: Option<u8>,
                familia: String,
            }
            #[derive(Deserialize)]
            struct W {
                nombre: String,
                descripcion: Option<String>,
                estado: Option<String>,
                tipo: Option<String>,
                mac: Option<String>,
                #[serde(default)]
                direcciones: Vec<WAddr>,
                #[serde(default)]
                puertas: Vec<String>,
                #[serde(default)]
                dns: Vec<String>,
            }
            let payload = stdout.find(['[', '{']).map(|i| stdout[i..].trim()).ok_or("La respuesta no contiene datos JSON.")?;
            let list: Vec<W> = if payload.starts_with('[') {
                serde_json::from_str(payload)
            } else {
                serde_json::from_str::<W>(payload).map(|w| vec![w])
            }
            .map_err(|e| format!("Respuesta inesperada: {e}"))?;
            let interfaces = list
                .into_iter()
                .map(|w| {
                    let pick = |fam: &str| {
                        w.direcciones.iter().filter(|a| a.familia == fam).map(|a| IpEntry { ip: a.ip.clone(), prefijo: a.prefijo }).collect::<Vec<_>>()
                    };
                    NetInterface {
                        ipv4: pick("InterNetwork"),
                        ipv6: pick("InterNetworkV6"),
                        nombre: w.nombre,
                        descripcion: w.descripcion,
                        estado: w.estado,
                        tipo: w.tipo,
                        mac: w.mac.filter(|m| !m.is_empty()),
                        puertas: w.puertas.into_iter().filter(|g| g != "0.0.0.0").collect(),
                        dns: w.dns,
                    }
                })
                .collect();
            Ok(NetworkConfig { interfaces, dns_global: Vec::new() })
        }
    }
}

/// Máscara decimal a partir del prefijo IPv4 (p. ej. 24 → 255.255.255.0).
pub fn mask_from_prefix(prefix: u8) -> Option<String> {
    (prefix <= 32).then(|| {
        let bits: u32 = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
        Ipv4Addr::from(bits).to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_only() {
        assert!(is_lan("192.168.1.13".parse().unwrap()));
        assert!(is_lan("10.0.0.5".parse().unwrap()));
        assert!(is_lan("169.254.3.4".parse().unwrap()));
        assert!(!is_lan("8.8.8.8".parse().unwrap()));
        assert_eq!(mask_from_prefix(24).unwrap(), "255.255.255.0");
        assert_eq!(mask_from_prefix(16).unwrap(), "255.255.0.0");
    }

    #[tokio::test]
    async fn tcp_states() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        let accepted = tcp_probe(Ipv4Addr::LOCALHOST, open, Duration::from_secs(2)).await;
        assert_eq!(accepted.estado, PortState::Aceptada);
        drop(listener);
        // Con el mínimo de 3 s, el rechazo se distingue aunque Windows reintente el SYN ~2 s.
        let refused = tcp_probe(Ipv4Addr::LOCALHOST, open, MIN_TCP_TIMEOUT).await;
        assert_eq!(refused.estado, PortState::Rechazada);
    }

    #[tokio::test]
    async fn icmp_loopback_and_silent() {
        let ok = icmp_probe(Ipv4Addr::LOCALHOST, Duration::from_secs(2)).await;
        assert!(ok.respondio, "{:?}", ok.detalle);
        let silent = icmp_probe("10.255.255.1".parse().unwrap(), Duration::from_millis(800)).await;
        assert!(!silent.respondio, "una IP que no responde debe quedar sin respuesta");
    }

    #[test]
    #[ignore = "requiere las salidas capturadas en NOCTIS_TEST_BASE"]
    fn real_dumps() {
        let dir = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let read = |n: &str| std::fs::read_to_string(std::path::Path::new(&dir).join(n)).unwrap();
        for (platform, file) in [(Platform::Windows, "win_network.txt"), (Platform::Linux, "linux_network.txt")] {
            let cfg = parse_network(platform, &read(file)).unwrap();
            for i in &cfg.interfaces {
                println!("{file}: {} estado={:?} mac={} ipv4={:?} puertas={:?} dns={:?}", i.nombre, i.estado, i.mac.is_some(),
                    i.ipv4.iter().map(|e| format!("/{}", e.prefijo.unwrap_or(0))).collect::<Vec<_>>(), i.puertas.len(), i.dns.len());
            }
            println!("{file}: dns_global={}", cfg.dns_global.len());
        }
        let svc = crate::services::parse_services(Platform::Windows, &read("win_services.txt")).unwrap();
        let running = svc.iter().filter(|s| s.estado == crate::services::ServiceState::Activo).count();
        let with_mem = svc.iter().filter(|s| s.memoria.is_some()).count();
        println!("servicios={} activos={running} con_memoria={with_mem}", svc.len());
        println!("spooler={:?}", crate::services::parse_services(Platform::Windows, &read("win_service_spooler.txt")).unwrap());
        println!("inexistente={:?}", crate::services::parse_services(Platform::Windows, &read("win_service_missing.txt")).unwrap());
    }

    #[test]
    fn linux_network() {
        let out = "#ADDR\n[{\"ifindex\":2,\"ifname\":\"eth0\",\"operstate\":\"UP\",\"link_type\":\"ether\",\"address\":\"d8:3a:dd:01:02:03\",\"addr_info\":[{\"family\":\"inet\",\"local\":\"192.168.1.11\",\"prefixlen\":24},{\"family\":\"inet6\",\"local\":\"fe80::1\",\"prefixlen\":64}]},{\"ifindex\":3,\"ifname\":\"wlan0\",\"operstate\":\"DOWN\",\"link_type\":\"ether\",\"address\":\"d8:3a:dd:01:02:04\",\"addr_info\":[]}]\n#ROUTE\n[{\"dst\":\"default\",\"gateway\":\"192.168.1.1\",\"dev\":\"eth0\"}]\n#ROUTE6\n\n#DNS\nnameserver 192.168.1.1\n";
        let cfg = parse_network(Platform::Linux, out).unwrap();
        assert_eq!(cfg.interfaces.len(), 2);
        assert_eq!(cfg.interfaces[0].puertas, vec!["192.168.1.1"]);
        assert_eq!(cfg.interfaces[0].ipv4[0].prefijo, Some(24));
        assert!(cfg.interfaces[1].ipv4.is_empty(), "interfaces sin dirección se admiten");
        assert_eq!(cfg.dns_global, vec!["192.168.1.1"]);
    }

    #[test]
    fn windows_network() {
        let out = r#"[{"direcciones":[{"prefijo":24,"ip":"192.168.1.10","familia":"InterNetwork"}],"nombre":"Ethernet","mac":"30:E1:71:2C:76:14","tipo":"Ethernet","puertas":["192.168.1.1"],"dns":["192.168.1.1"],"descripcion":"Realtek","estado":"Up"},{"direcciones":[],"nombre":"Wi-Fi","mac":"","tipo":"Wireless80211","puertas":[],"dns":[],"descripcion":"Intel","estado":"Down"}]"#;
        let cfg = parse_network(Platform::Windows, out).unwrap();
        assert_eq!(cfg.interfaces[0].ipv4[0].ip, "192.168.1.10");
        assert_eq!(cfg.interfaces[1].mac, None);
    }
}
