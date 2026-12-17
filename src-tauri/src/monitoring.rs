//! Interpretación de las consultas de monitoreo (acciones 8 a 12).
//! Cada parser recibe la salida real del equipo y produce valores con unidades explícitas
//! (bytes, porcentaje, milisegundos). Un dato que no se pudo obtener queda en `None`
//! y la interfaz lo muestra como "No disponible".

use serde::{Deserialize, Serialize};

use crate::store::Platform;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub nombre: Option<String>,
    pub sistema: Option<String>,
    pub version: Option<String>,
    pub arquitectura: Option<String>,
    pub procesador: Option<String>,
    pub modelo: Option<String>,
    pub nucleos: Option<u32>,
    /// Memoria instalada visible para el sistema, en bytes.
    pub memoria_instalada: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuReading {
    /// Porcentaje de tiempo de CPU no inactivo en el intervalo, promedio de todos los núcleos.
    pub porcentaje: f64,
    /// Intervalo realmente medido entre las dos muestras.
    pub intervalo_ms: u64,
    pub nucleos: Option<u32>,
    /// Carga media de 1, 5 y 15 minutos (solo Linux; Windows no la ofrece).
    pub carga: Option<[f64; 3]>,
    pub metodo: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReading {
    pub total: u64,
    pub disponible: u64,
    /// total − disponible.
    pub usada: u64,
    pub libre: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_usada: Option<u64>,
    /// Qué significa "disponible" según la fuente del sistema.
    pub fuente: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    /// Punto de montaje (Linux) o unidad (Windows).
    pub ubicacion: String,
    pub dispositivo: Option<String>,
    pub etiqueta: Option<String>,
    pub tipo: Option<String>,
    pub total: u64,
    pub usado: u64,
    pub libre: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEntry {
    pub pid: u32,
    pub nombre: String,
    pub usuario: Option<String>,
    /// % de CPU en el intervalo, normalizado a todos los núcleos. `None`: requiere permisos o
    /// el proceso no existía en la primera muestra.
    pub cpu: Option<f64>,
    /// Memoria residente (Linux RSS / Windows Working Set), en bytes.
    pub memoria: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessList {
    pub procesos: Vec<ProcessEntry>,
    pub intervalo_ms: u64,
    pub nucleos: Option<u32>,
    pub nota: String,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

fn kv_lines(stdout: &str) -> std::collections::HashMap<&str, &str> {
    stdout
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect()
}

/// Extrae el último bloque JSON de la salida (PowerShell puede anteponer avisos).
fn json_payload(stdout: &str) -> Result<&str, String> {
    let start = stdout.find(['{', '[']).ok_or("La respuesta no contiene datos JSON.")?;
    Ok(stdout[start..].trim())
}

// ---------------------------------------------------------------- Información (acción 8)

pub fn parse_info(platform: Platform, stdout: &str) -> Result<DeviceInfo, String> {
    match platform {
        Platform::Linux => {
            let kv = kv_lines(stdout);
            if kv.is_empty() {
                return Err("La consulta no devolvió datos del equipo.".into());
            }
            Ok(DeviceInfo {
                nombre: non_empty(kv.get("nombre").copied()),
                sistema: non_empty(kv.get("sistema").copied()),
                version: non_empty(kv.get("version").copied()).map(|v| format!("Kernel {v}")),
                arquitectura: non_empty(kv.get("arquitectura").copied()),
                procesador: non_empty(kv.get("procesador").copied()),
                modelo: non_empty(kv.get("modelo").copied()),
                nucleos: kv.get("nucleos").and_then(|v| v.parse().ok()),
                memoria_instalada: kv.get("memoria_kib").and_then(|v| v.parse::<u64>().ok()).map(|k| k * 1024),
            })
        }
        Platform::Windows => {
            #[derive(Deserialize)]
            struct W {
                nombre: Option<String>,
                sistema: Option<String>,
                version: Option<String>,
                arquitectura: Option<String>,
                procesador: Option<String>,
                modelo: Option<String>,
                nucleos: Option<u32>,
                memoria: Option<u64>,
            }
            let w: W = serde_json::from_str(json_payload(stdout)?).map_err(|e| format!("Respuesta inesperada: {e}"))?;
            Ok(DeviceInfo {
                nombre: non_empty(w.nombre.as_deref()),
                sistema: non_empty(w.sistema.as_deref()),
                version: non_empty(w.version.as_deref()),
                arquitectura: non_empty(w.arquitectura.as_deref()),
                procesador: non_empty(w.procesador.as_deref()),
                modelo: non_empty(w.modelo.as_deref()),
                nucleos: w.nucleos,
                memoria_instalada: w.memoria.filter(|m| *m > 0),
            })
        }
    }
}

// ---------------------------------------------------------------- CPU (acción 9)

pub fn parse_cpu(platform: Platform, stdout: &str) -> Result<CpuReading, String> {
    match platform {
        Platform::Linux => {
            // Campos de /proc/stat: user nice system idle iowait irq softirq steal (guest ya incluido en user).
            let samples: Vec<Vec<u64>> = stdout
                .lines()
                .filter(|l| l.starts_with("cpu "))
                .map(|l| l.split_whitespace().skip(1).take(8).filter_map(|v| v.parse().ok()).collect())
                .collect();
            let field = |name: &str| {
                stdout
                    .lines()
                    .find_map(|l| l.strip_prefix(name))
                    .map(str::trim)
            };
            let [a, b] = samples.as_slice() else {
                return Err("No se obtuvieron las dos muestras de /proc/stat.".into());
            };
            if a.len() < 5 || b.len() < 5 {
                return Err("Formato de /proc/stat no reconocido.".into());
            }
            let total = |s: &Vec<u64>| s.iter().sum::<u64>();
            let idle = |s: &Vec<u64>| s[3] + s[4];
            let d_total = total(b).saturating_sub(total(a));
            let d_idle = idle(b).saturating_sub(idle(a));
            if d_total == 0 {
                return Err("El intervalo de muestreo fue demasiado corto para medir.".into());
            }
            let nucleos: Option<u32> = field("nucleos").and_then(|v| v.parse().ok());
            let clk: Option<u64> = field("clk").and_then(|v| v.parse().ok());
            let carga = field("carga").and_then(|v| {
                let n: Vec<f64> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                (n.len() == 3).then(|| [n[0], n[1], n[2]])
            });
            // Intervalo real: jiffies de todos los núcleos / (CLK_TCK × núcleos).
            let intervalo_ms = match (clk, nucleos) {
                (Some(c), Some(n)) if c > 0 && n > 0 => d_total * 1000 / (c * u64::from(n)),
                _ => 0,
            };
            Ok(CpuReading {
                porcentaje: round2(100.0 * (d_total - d_idle.min(d_total)) as f64 / d_total as f64),
                intervalo_ms,
                nucleos,
                carga,
                metodo: "Dos lecturas de /proc/stat: tiempo no inactivo (excluye idle e iowait) / tiempo total.".into(),
            })
        }
        Platform::Windows => {
            let samples: Vec<Vec<u64>> = stdout
                .lines()
                .filter_map(|l| l.strip_prefix("muestra "))
                .map(|l| l.split_whitespace().filter_map(|v| v.parse().ok()).collect())
                .collect();
            let field = |name: &str| stdout.lines().find_map(|l| l.strip_prefix(name)).map(str::trim);
            let [a, b] = samples.as_slice() else {
                return Err("No se obtuvieron las dos muestras de GetSystemTimes.".into());
            };
            if a.len() < 4 || b.len() < 4 {
                return Err("Formato de muestra no reconocido.".into());
            }
            // kernel incluye el tiempo inactivo.
            let d_idle = b[0].saturating_sub(a[0]);
            let d_busy_total = b[1].saturating_sub(a[1]) + b[2].saturating_sub(a[2]);
            if d_busy_total == 0 {
                return Err("El intervalo de muestreo fue demasiado corto para medir.".into());
            }
            let freq: u64 = field("frecuencia").and_then(|v| v.parse().ok()).unwrap_or(0);
            let intervalo_ms = (b[3].saturating_sub(a[3]) * 1000).checked_div(freq).unwrap_or(0);
            Ok(CpuReading {
                porcentaje: round2(100.0 * (d_busy_total - d_idle.min(d_busy_total)) as f64 / d_busy_total as f64),
                intervalo_ms,
                nucleos: field("nucleos").and_then(|v| v.parse().ok()),
                carga: None,
                metodo: "Dos lecturas de GetSystemTimes: (núcleo + usuario − inactivo) / (núcleo + usuario).".into(),
            })
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ---------------------------------------------------------------- RAM (acción 10)

pub fn parse_memory(platform: Platform, stdout: &str) -> Result<MemoryReading, String> {
    match platform {
        Platform::Linux => {
            let kib = |key: &str| {
                stdout.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    (k.trim() == key).then(|| v.split_whitespace().next()?.parse::<u64>().ok().map(|n| n * 1024))?
                })
            };
            let total = kib("MemTotal").ok_or("/proc/meminfo no informa MemTotal.")?;
            let (disponible, fuente) = match kib("MemAvailable") {
                Some(v) => (v, "MemAvailable de /proc/meminfo: estimación del kernel de la memoria utilizable sin recurrir a swap (incluye caché recuperable)."),
                None => (
                    kib("MemFree").unwrap_or(0) + kib("Buffers").unwrap_or(0) + kib("Cached").unwrap_or(0),
                    "Kernel sin MemAvailable: se aproxima con MemFree + Buffers + Cached.",
                ),
            };
            let swap_total = kib("SwapTotal");
            Ok(MemoryReading {
                total,
                disponible,
                usada: total.saturating_sub(disponible),
                libre: kib("MemFree"),
                swap_total,
                swap_usada: swap_total.zip(kib("SwapFree")).map(|(t, f)| t.saturating_sub(f)),
                fuente: fuente.into(),
            })
        }
        Platform::Windows => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct W {
                total: u64,
                disponible: u64,
                libre: Option<u64>,
                swap_total: Option<u64>,
                swap_libre: Option<u64>,
            }
            let w: W = serde_json::from_str(json_payload(stdout)?).map_err(|e| format!("Respuesta inesperada: {e}"))?;
            if w.total == 0 {
                return Err("El equipo no informó la memoria total.".into());
            }
            Ok(MemoryReading {
                total: w.total,
                disponible: w.disponible,
                usada: w.total.saturating_sub(w.disponible),
                libre: w.libre,
                swap_total: w.swap_total.filter(|v| *v > 0),
                swap_usada: w.swap_total.zip(w.swap_libre).map(|(t, f)| t.saturating_sub(f)),
                fuente: "GlobalMemoryStatusEx (ullAvailPhys): memoria libre más la lista en espera que Windows puede reutilizar de inmediato.".into(),
            })
        }
    }
}

// ---------------------------------------------------------------- Almacenamiento (acción 11)

pub fn parse_storage(platform: Platform, stdout: &str) -> Result<Vec<Disk>, String> {
    match platform {
        Platform::Linux => {
            // df -P -B1 -T: Filesystem Type 1-blocks Used Available Capacity Mounted-on
            let disks: Vec<Disk> = stdout
                .lines()
                .skip_while(|l| !l.starts_with("Filesystem"))
                .skip(1)
                .filter_map(|line| {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() < 7 {
                        return None;
                    }
                    Some(Disk {
                        ubicacion: parts[6..].join(" "),
                        dispositivo: Some(parts[0].to_string()),
                        etiqueta: None,
                        tipo: Some(parts[1].to_string()),
                        total: parts[2].parse().ok()?,
                        usado: parts[3].parse().ok()?,
                        libre: parts[4].parse().ok()?,
                    })
                })
                .filter(|d| d.total > 0)
                .collect();
            if disks.is_empty() {
                Err("df no devolvió sistemas de archivos.".into())
            } else {
                Ok(disks)
            }
        }
        Platform::Windows => {
            #[derive(Deserialize)]
            struct W {
                ubicacion: String,
                etiqueta: Option<String>,
                tipo: Option<String>,
                total: Option<u64>,
                libre: Option<u64>,
            }
            let payload = json_payload(stdout)?;
            let list: Vec<W> = if payload.starts_with('[') {
                serde_json::from_str(payload)
            } else {
                serde_json::from_str::<W>(payload).map(|w| vec![w])
            }
            .map_err(|e| format!("Respuesta inesperada: {e}"))?;
            Ok(list
                .into_iter()
                .filter_map(|w| {
                    let total = w.total.filter(|t| *t > 0)?;
                    let libre = w.libre.unwrap_or(0);
                    Some(Disk {
                        ubicacion: w.ubicacion,
                        dispositivo: None,
                        etiqueta: non_empty(w.etiqueta.as_deref()),
                        tipo: non_empty(w.tipo.as_deref()),
                        total,
                        usado: total.saturating_sub(libre),
                        libre,
                    })
                })
                .collect())
        }
    }
}

// ---------------------------------------------------------------- Procesos (acción 12)

pub fn parse_processes(platform: Platform, stdout: &str) -> Result<ProcessList, String> {
    match platform {
        Platform::Linux => {
            let mut section = "";
            let mut first = std::collections::HashMap::new();
            let mut second = std::collections::HashMap::new();
            let mut meta: Vec<f64> = Vec::new();
            let mut listed = Vec::new();
            for line in stdout.lines() {
                if let Some(rest) = line.strip_prefix('#') {
                    section = rest.split_whitespace().next().unwrap_or("");
                    if section == "M" {
                        meta = rest.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
                    }
                    continue;
                }
                match section {
                    "A" | "B" => {
                        let mut it = line.split_whitespace();
                        if let (Some(pid), Some(ticks)) = (it.next().and_then(|p| p.parse::<u32>().ok()), it.next().and_then(|t| t.parse::<u64>().ok())) {
                            if section == "A" { first.insert(pid, ticks) } else { second.insert(pid, ticks) };
                        }
                    }
                    "P" => {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 4 {
                            if let Ok(pid) = parts[0].parse::<u32>() {
                                listed.push((pid, parts[1].to_string(), parts[2].parse::<u64>().ok(), parts[3..].join(" ")));
                            }
                        }
                    }
                    _ => {}
                }
            }
            let [clk, cores, up0, up1] = meta.as_slice() else {
                return Err("La consulta de procesos no devolvió los metadatos de medición.".into());
            };
            let elapsed = up1 - up0;
            if listed.is_empty() {
                return Err("ps no devolvió procesos.".into());
            }
            let procesos = listed
                .into_iter()
                .map(|(pid, user, rss_kib, name)| {
                    let cpu = match (first.get(&pid), second.get(&pid)) {
                        (Some(a), Some(b)) if elapsed > 0.0 && *clk > 0.0 && *cores > 0.0 => {
                            Some(round2(100.0 * (b.saturating_sub(*a)) as f64 / clk / elapsed / cores))
                        }
                        _ => None,
                    };
                    ProcessEntry { pid, nombre: name, usuario: Some(user), cpu, memoria: rss_kib.map(|k| k * 1024) }
                })
                .collect();
            Ok(ProcessList {
                procesos,
                intervalo_ms: (elapsed * 1000.0).round() as u64,
                nucleos: Some(*cores as u32),
                nota: "CPU: diferencia de utime+stime en /proc/<pid>/stat entre dos muestras, dividida por el intervalo y el número de núcleos (100 % = todos los núcleos ocupados). Memoria: RSS.".into(),
            })
        }
        Platform::Windows => {
            #[derive(Deserialize)]
            struct WP {
                pid: u32,
                nombre: String,
                usuario: Option<String>,
                cpu: Option<f64>,
                memoria: Option<u64>,
            }
            #[derive(Deserialize)]
            struct W {
                intervalo: f64,
                nucleos: Option<u32>,
                procesos: serde_json::Value,
            }
            let w: W = serde_json::from_str(json_payload(stdout)?).map_err(|e| format!("Respuesta inesperada: {e}"))?;
            let list: Vec<WP> = match w.procesos {
                serde_json::Value::Array(_) => serde_json::from_value(w.procesos),
                other => serde_json::from_value::<WP>(other).map(|p| vec![p]),
            }
            .map_err(|e| format!("Respuesta inesperada: {e}"))?;
            let any_user = list.iter().any(|p| p.usuario.is_some());
            Ok(ProcessList {
                procesos: list
                    .into_iter()
                    .map(|p| ProcessEntry { pid: p.pid, nombre: p.nombre, usuario: non_empty(p.usuario.as_deref()), cpu: p.cpu.map(round2), memoria: p.memoria })
                    .collect(),
                intervalo_ms: (w.intervalo * 1000.0).round() as u64,
                nucleos: w.nucleos,
                nota: format!(
                    "CPU: diferencia de TotalProcessorTime entre dos muestras, dividida por el intervalo y el número de núcleos. Memoria: Working Set. Sin dato = Windows negó el acceso (requiere permisos).{}",
                    if any_user { "" } else { " Usuario no disponible: requiere una sesión con privilegios elevados." }
                ),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fixtures construidos a partir de salidas reales (anonimizadas).
    const LINUX_INFO: &str = "nombre=raspi01\nsistema=Debian GNU/Linux 12 (bookworm)\nversion=6.6.31+rpt-rpi-2712\narquitectura=aarch64\nprocesador=Cortex-A76\nmodelo=Raspberry Pi 5 Model B Rev 1.0\nnucleos=4\nmemoria_kib=8245904\n";
    const WIN_INFO: &str = r#"{"version":"10.0.19045 (build 19045)","arquitectura":"64-bit","procesador":"Intel(R) Core(TM) i5","nombre":"BOSGAME","modelo":"","nucleos":4,"memoria":8472920064,"sistema":"Microsoft Windows 10 Pro"}"#;
    const LINUX_CPU: &str = "cpu  329 0 234 787 0 7 0 0 0 0\ncpu  495 0 328 958 0 8 0 0 0 0\ncarga 0.52 0.58 0.59\nnucleos 4\nclk 100\n";
    const WIN_CPU: &str = "muestra 10361894687500 11533354531250 2121533906250 6721907515990\nmuestra 10361926718750 11533390312500 2121539375000 6721917718317\nfrecuencia 10000000\nnucleos 4\n";
    const LINUX_MEM: &str = "MemTotal:        8274336 kB\nMemFree:         2882348 kB\nMemAvailable:    5000000 kB\nBuffers:           34032 kB\nCached:           188576 kB\nSwapTotal:       2097148 kB\nSwapFree:        2097148 kB\n";
    const WIN_MEM: &str = r#"{"libre":2846187520,"disponible":2841403392,"swapTotal":10202071040,"total":8472920064,"swapLibre":8944353280}"#;
    const LINUX_DF: &str = "Filesystem     Type      1-blocks         Used    Available Capacity Mounted on\n/dev/mmcblk0p2 ext4  62000000000 9000000000 50000000000      16% /\n/dev/mmcblk0p1 vfat    535000000   70000000   465000000      14% /boot/firmware\n/dev/sda1      exfat 1000000000 1000 999999000 1% /media/usb disk\n";
    const WIN_DF: &str = r#"[{"etiqueta":"Windows","libre":684853653504,"ubicacion":"C:","total":983496126464,"tipo":"NTFS"},{"etiqueta":"RECOVERY","libre":1842249728,"ubicacion":"D:","total":15384702976,"tipo":"NTFS"}]"#;
    const LINUX_PS: &str = "#A\n1 10\n35 100\n36 0\n#B\n1 10\n35 150\n36 0\n99 5\n#M 100 4 5.00 6.00\n#P\n    1 root       328 systemd\n   35 adminlab  2400 python3\n   36 adminlab   800 servicio practica\n   99 root       100 ps\n";
    const WIN_PS: &str = r#"{"procesos":[{"nombre":"sshd","pid":4100,"memoria":3825664,"cpu":0.5,"usuario":"BOSGAME\\adminlab"},{"nombre":"System","pid":4,"memoria":1000,"cpu":null,"usuario":null}],"intervalo":1.0123,"nucleos":4}"#;

    /// Interpreta las salidas reales capturadas con `local_dump_monitor` (no se versionan).
    #[test]
    #[ignore = "requiere las salidas capturadas en NOCTIS_TEST_BASE"]
    fn real_dumps() {
        let dir = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let read = |n: &str| std::fs::read_to_string(std::path::Path::new(&dir).join(n)).unwrap();
        for (platform, prefix) in [(Platform::Windows, "win"), (Platform::Linux, "linux")] {
            println!("== {prefix}");
            println!("{:?}", parse_info(platform, &read(&format!("{prefix}_info.txt"))).unwrap());
            println!("{:?}", parse_cpu(platform, &read(&format!("{prefix}_cpu.txt"))).unwrap());
            println!("{:?}", parse_memory(platform, &read(&format!("{prefix}_memory.txt"))).unwrap());
            println!("{:?}", parse_storage(platform, &read(&format!("{prefix}_storage.txt"))).unwrap());
            let p = parse_processes(platform, &read(&format!("{prefix}_processes.txt"))).unwrap();
            let with_cpu = p.procesos.iter().filter(|x| x.cpu.is_some()).count();
            println!("procesos={} con_cpu={} intervalo_ms={} suma_cpu={:.2}", p.procesos.len(), with_cpu, p.intervalo_ms,
                p.procesos.iter().filter_map(|x| x.cpu).sum::<f64>());
        }
    }

    #[test]
    fn info() {
        let l = parse_info(Platform::Linux, LINUX_INFO).unwrap();
        assert_eq!(l.modelo.as_deref(), Some("Raspberry Pi 5 Model B Rev 1.0"));
        assert_eq!(l.memoria_instalada, Some(8245904 * 1024));
        let w = parse_info(Platform::Windows, WIN_INFO).unwrap();
        assert_eq!(w.nombre.as_deref(), Some("BOSGAME"));
        assert_eq!(w.modelo, None, "cadena vacía = no disponible");
        let empty = parse_info(Platform::Linux, "nombre=x\nprocesador=\n").unwrap();
        assert_eq!(empty.procesador, None);
    }

    #[test]
    fn cpu() {
        let l = parse_cpu(Platform::Linux, LINUX_CPU).unwrap();
        // Δtotal = 1789-1357 = 432; Δidle = 958-787 = 171 → (432-171)/432 = 60.42 %
        assert_eq!(l.porcentaje, 60.42);
        assert_eq!(l.intervalo_ms, 1080); // 432 jiffies / (100 Hz × 4 núcleos)
        assert_eq!(l.carga, Some([0.52, 0.58, 0.59]));
        let w = parse_cpu(Platform::Windows, WIN_CPU).unwrap();
        assert!((0.0..=100.0).contains(&w.porcentaje));
        assert_eq!(w.intervalo_ms, 1020);
        assert!(parse_cpu(Platform::Linux, "cpu  1 1 1 1 1 1 1 1\n").is_err());
    }

    #[test]
    fn memory() {
        let l = parse_memory(Platform::Linux, LINUX_MEM).unwrap();
        assert_eq!(l.total, 8274336 * 1024);
        assert_eq!(l.usada, (8274336 - 5000000) * 1024);
        assert_eq!(l.swap_usada, Some(0));
        let w = parse_memory(Platform::Windows, WIN_MEM).unwrap();
        assert_eq!(w.usada, 8472920064 - 2841403392);
    }

    #[test]
    fn storage() {
        let l = parse_storage(Platform::Linux, LINUX_DF).unwrap();
        assert_eq!(l.len(), 3);
        assert_eq!(l[2].ubicacion, "/media/usb disk", "puntos de montaje con espacios");
        assert_eq!(l[0].usado, 9_000_000_000);
        let w = parse_storage(Platform::Windows, WIN_DF).unwrap();
        assert_eq!(w[0].usado, 983496126464 - 684853653504);
        let single = parse_storage(Platform::Windows, r#"{"ubicacion":"C:","total":10,"libre":4}"#).unwrap();
        assert_eq!(single.len(), 1);
    }

    #[test]
    fn processes() {
        let l = parse_processes(Platform::Linux, LINUX_PS).unwrap();
        let py = l.procesos.iter().find(|p| p.pid == 35).unwrap();
        // 50 ticks / 100 Hz / 1 s / 4 núcleos = 12.5 %
        assert_eq!(py.cpu, Some(12.5));
        assert_eq!(py.memoria, Some(2400 * 1024));
        assert_eq!(l.procesos.iter().find(|p| p.pid == 36).unwrap().nombre, "servicio practica");
        assert_eq!(l.procesos.iter().find(|p| p.pid == 99).unwrap().cpu, None, "no existía en la primera muestra");
        let w = parse_processes(Platform::Windows, WIN_PS).unwrap();
        assert_eq!(w.procesos[1].cpu, None, "protegido: requiere permisos");
        assert_eq!(w.intervalo_ms, 1012);
    }
}
