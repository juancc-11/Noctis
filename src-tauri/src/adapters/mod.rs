//! Adaptadores por plataforma: plantillas controladas de instrucciones remotas.
//! Los valores interpolados ya vienen validados (ver `validators`) y además se citan;
//! los datos libres (nombres, registros) nunca se concatenan como texto de órdenes.

mod linux_adapter;
mod windows_adapter;

pub use linux_adapter::LinuxAdapter;
pub use windows_adapter::WindowsAdapter;

use crate::store::Platform;

/// Encabezado de `actividad.csv` (registro mínimo de una operación).
pub const ACTIVITY_HEADER: &str =
    "sesion,operacion,estudiante,equipo,fecha,accion,origen,destino,parametros,resultado,verificado,error,evidencia";

/// Subcarpetas obligatorias de la carpeta del estudiante.
pub const STUDENT_SUBFOLDERS: [&str; 6] = ["Archivos", "Respaldos", "Restaurados", "Evidencias", "Informes", "Temporales"];

/// Instrucción lista para enviar por SSH.
#[derive(Debug, Clone)]
pub struct RemoteCommand {
    /// Texto legible que se muestra y se registra como "instrucción real".
    pub instruccion: String,
    /// Texto exacto enviado al canal SSH.
    pub command: String,
    /// Datos enviados por la entrada estándar (no forman parte de la orden).
    pub stdin: Option<Vec<u8>>,
}

pub trait PlatformAdapter: Send + Sync {
    /// Ruta de la carpeta del estudiante en el sistema de destino.
    fn student_dir(&self, base: &str, id: &str) -> String;
    /// Nombre del equipo y descripción del sistema operativo (dos líneas).
    fn identity(&self) -> RemoteCommand;
    /// `true` si la descripción del sistema corresponde a esta plataforma.
    fn os_matches(&self, os_line: &str) -> bool;
    /// Crea la estructura sin borrar lo existente. Líneas `ESTADO|elemento|detalle`.
    fn prepare_folder(&self, base: &str, id: &str, identificacion: &str) -> RemoteCommand;
    /// Paso con privilegios (solo Linux): crea la carpeta y la asigna al usuario de la sesión.
    fn prepare_folder_privileged(&self, base: &str, id: &str, user: &str, password: Option<&str>) -> Option<RemoteCommand>;
    /// Comprobación independiente de la ejecución: lista qué existe realmente.
    fn verify_folder(&self, base: &str, id: &str) -> RemoteCommand;
    /// Añade líneas a `actividad.csv`.
    fn append_activity(&self, base: &str, id: &str, lines: &str) -> RemoteCommand;
    /// Termina con código 0 si `actividad.csv` ya contiene la operación (evita duplicados).
    fn activity_contains(&self, base: &str, id: &str, operation_id: &str) -> RemoteCommand;

    // ---------- Monitoreo (acciones 8 a 12) ----------
    /// Nombre, sistema, versión, arquitectura, procesador y memoria instalada.
    fn device_info(&self) -> RemoteCommand;
    /// Dos muestras de tiempo de CPU separadas por `sample_ms`.
    fn cpu(&self, sample_ms: u64) -> RemoteCommand;
    fn memory(&self) -> RemoteCommand;
    fn storage(&self) -> RemoteCommand;
    /// Procesos con dos muestras de tiempo de CPU para calcular el uso instantáneo.
    fn processes(&self, sample_ms: u64) -> RemoteCommand;

    // ---------- Red y servicios (acciones 13, 16 a 19) ----------
    /// Interfaces con IP, MAC, prefijo, puerta de enlace y DNS.
    fn network_config(&self) -> RemoteCommand;
    /// Todos los servicios con estado real, PID y memoria.
    fn services(&self) -> RemoteCommand;
    /// Estado de un servicio (nombre ya validado).
    fn service_status(&self, name: &str) -> RemoteCommand;
    /// Iniciar/detener/reiniciar. En Linux, `elevation` elige entre `systemctl` directo (polkit),
    /// `sudo -n` o `sudo -S`, siempre como orden simple (sin `sh -c`) para que coincida con una
    /// regla de sudo limitada al servicio. Windows lo ignora.
    fn service_control(&self, name: &str, action: crate::services::ServiceAction, elevation: crate::services::Elevation<'_>) -> RemoteCommand;

    // ---------- Archivos y respaldos (acciones 22 a 26 y 31); rutas en formato nativo ----------
    /// SHA-256 de un archivo remoto (salida: el hash en hexadecimal).
    fn hash_file(&self, path: &str) -> RemoteCommand;
    /// Copia dentro del equipo; termina con código 3 y `EXISTE` si el destino ya existe.
    fn copy_file(&self, src: &str, dst: &str) -> RemoteCommand;
    /// Archivos con tamaño y SHA-256 relativos a `dir` (con `raiz`, excluye Respaldos y Restaurados).
    fn hash_tree(&self, dir: &str, raiz: bool) -> RemoteCommand;
    /// Empaqueta el contenido de `dir` en `archive` (código 3 si ya existe).
    fn backup_create(&self, dir: &str, archive: &str, raiz: bool) -> RemoteCommand;
    /// Extrae `archive` en la carpeta `target` (separada de los originales).
    fn backup_restore(&self, archive: &str, target: &str) -> RemoteCommand;
    /// Extensión del paquete de respaldo en esta plataforma.
    fn backup_extension(&self) -> &'static str;

    // ---------- Acción 32: menú de cinco instrucciones (plantillas controladas) ----------
    /// Opción 1: puertos TCP en escucha y proceso asociado. `priv_mode`: Some(None)=sudo -n,
    /// Some(Some(pwd))=sudo -S, None=sin privilegios (Linux; Windows lo ignora).
    fn listening_ports(&self, priv_mode: Option<Option<&str>>) -> RemoteCommand;
    /// Opción 2 por PID: detalles del proceso y servicio/unidad que lo administra.
    fn process_by_pid(&self, pid: u32) -> RemoteCommand;
    /// Opción 2 por nombre: estado del servicio y su política de reinicio.
    fn service_details(&self, name: &str) -> RemoteCommand;
    /// Opción 4: terminar un proceso por PID (Linux: sudo -n / sudo -S según `password`).
    fn kill_process(&self, pid: u32, password: Option<&str>) -> RemoteCommand;
}

pub fn for_platform(platform: Platform) -> &'static dyn PlatformAdapter {
    match platform {
        Platform::Windows => &WindowsAdapter,
        Platform::Linux => &LinuxAdapter,
    }
}

/// Resultado de un elemento en la salida `ESTADO|elemento|detalle`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemStatus {
    pub estado: String,
    pub elemento: String,
    pub detalle: Option<String>,
}

pub fn parse_items(stdout: &str) -> Vec<ItemStatus> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(3, '|');
            let estado = parts.next()?.trim();
            let elemento = parts.next()?.trim();
            if estado.is_empty() || !estado.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                return None;
            }
            Some(ItemStatus {
                estado: estado.to_string(),
                elemento: elemento.to_string(),
                detalle: parts.next().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()),
            })
        })
        .collect()
}

/// Pruebas de los scripts reales ejecutados localmente (carpetas temporales).
/// Windows: PowerShell local. Linux: `sh` de WSL. Ejecutar con:
/// `NOCTIS_TEST_BASE=<carpeta temporal> cargo test --lib local_ -- --ignored --nocapture`
#[cfg(all(test, windows))]
mod local_script_tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn run(program: &str, args: &[&str], stdin: Option<&[u8]>) -> (Option<i32>, String) {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("no se pudo lanzar el proceso");
        {
            let mut input = child.stdin.take().unwrap();
            if let Some(data) = stdin {
                input.write_all(data).unwrap();
            }
        }
        let out = child.wait_with_output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        (out.status.code(), text)
    }

    fn states(text: &str) -> Vec<(String, String)> {
        parse_items(text).into_iter().map(|i| (i.estado, i.elemento)).collect()
    }

    #[test]
    #[ignore = "ejecuta PowerShell local en una carpeta temporal"]
    fn local_windows_scripts() {
        let base = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let a = WindowsAdapter;
        let cmd = a.prepare_folder(&base, "AMartinez", "Nombre completo: Alonso Martínez\n");
        let (code, out) = run("cmd", &["/C", &cmd.command], None);
        println!("--- preparar (1)\n{out}");
        assert_eq!(code, Some(0));
        assert!(states(&out).contains(&("CREADO".into(), "Archivos".into())));

        // Segunda vez: conserva todo lo existente.
        let (code, out) = run("cmd", &["/C", &cmd.command], None);
        println!("--- preparar (2)\n{out}");
        assert_eq!(code, Some(0));
        assert!(states(&out).iter().all(|(e, _)| e == "EXISTE"));

        let (code, out) = run("cmd", &["/C", &a.verify_folder(&base, "AMartinez").command], None);
        println!("--- verificar\n{out}");
        assert_eq!(code, Some(0));
        assert_eq!(states(&out).iter().filter(|(e, _)| e == "OK").count(), 8);
        assert!(states(&out).contains(&("ESCRIBIBLE".into(), "actividad.csv".into())));

        let line = "\"S1\",\"op-123\",\"AMartinez\",\"BOSGAME\",\"2026\",\"7 Prueba ñ\",\"\",\"\",\"\",\"completado\",\"si\",\"\",\"\"\r\n";
        let (code, out) = run("cmd", &["/C", &a.append_activity(&base, "AMartinez", line).command], None);
        println!("--- agregar\n{out}");
        assert_eq!(code, Some(0));
        let (code, _) = run("cmd", &["/C", &a.activity_contains(&base, "AMartinez", "op-123").command], None);
        assert_eq!(code, Some(0), "debe encontrar la operación");
        let (code, _) = run("cmd", &["/C", &a.activity_contains(&base, "AMartinez", "op-999").command], None);
        assert_eq!(code, Some(1), "no debe encontrar una operación inexistente");

        let dir = std::path::Path::new(&base).join("AMartinez");
        let ident = std::fs::read_to_string(dir.join("identificacion.txt")).unwrap();
        assert_eq!(ident, "Nombre completo: Alonso Martínez\n", "UTF-8 sin BOM y con tilde");
        let csv = std::fs::read_to_string(dir.join("actividad.csv")).unwrap();
        assert!(csv.starts_with(ACTIVITY_HEADER));
        assert!(csv.contains("7 Prueba ñ"));
        println!("--- actividad.csv\n{csv}");
    }

    /// Guarda la salida real de las consultas de monitoreo (fixtures para los parsers).
    #[test]
    #[ignore = "ejecuta las consultas de monitoreo en PowerShell local y en WSL"]
    fn local_dump_monitor() {
        let out_dir = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let save = |name: &str, text: &str| std::fs::write(std::path::Path::new(&out_dir).join(name), text).unwrap();
        let w = WindowsAdapter;
        for (name, cmd) in [
            ("win_info.txt", w.device_info()),
            ("win_cpu.txt", w.cpu(1000)),
            ("win_memory.txt", w.memory()),
            ("win_storage.txt", w.storage()),
            ("win_processes.txt", w.processes(1000)),
            ("win_network.txt", w.network_config()),
            ("win_services.txt", w.services()),
            ("win_service_spooler.txt", w.service_status("Spooler")),
            ("win_service_missing.txt", w.service_status("NoctisNoExiste")),
        ] {
            let (code, out) = run("cmd", &["/C", &cmd.command], None);
            println!("{name}: código {code:?}, {} bytes", out.len());
            save(name, &out);
        }
        let l = LinuxAdapter;
        for (name, cmd) in [
            ("linux_info.txt", l.device_info()),
            ("linux_cpu.txt", l.cpu(1000)),
            ("linux_memory.txt", l.memory()),
            ("linux_storage.txt", l.storage()),
            ("linux_processes.txt", l.processes(1000)),
            ("linux_network.txt", l.network_config()),
        ] {
            let file = std::path::Path::new(&out_dir).join("cmd.sh");
            std::fs::write(&file, &cmd.command).unwrap();
            let wsl_path = format!("/mnt/{}/{}", out_dir[..1].to_lowercase(), file.to_string_lossy()[3..].replace('\\', "/"));
            let (code, out) = run("wsl.exe", &["-e", "sh", &wsl_path], None);
            println!("{name}: código {code:?}, {} bytes", out.len());
            save(name, &out);
        }
    }

    #[test]
    #[ignore = "ejecuta sh en WSL dentro de /tmp"]
    fn local_linux_scripts() {
        let script_dir = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let a = LinuxAdapter;
        let base = "/tmp/noctis-prueba";
        // Cada orden se guarda en un archivo y se ejecuta con sh dentro de WSL (igual que la recibiría sshd).
        let exec = |name: &str, cmd: &RemoteCommand| {
            let file = std::path::Path::new(&script_dir).join(format!("{name}.sh"));
            std::fs::write(&file, &cmd.command).unwrap();
            let wsl_path = format!(
                "/mnt/{}/{}",
                script_dir[..1].to_lowercase(),
                file.to_string_lossy()[3..].replace('\\', "/")
            );
            run("wsl.exe", &["-e", "sh", &wsl_path], cmd.stdin.as_deref())
        };
        let _ = run("wsl.exe", &["-e", "rm", "-rf", base], None);

        let cmd = a.prepare_folder(base, "AMartinez", "Nombre completo: Alonso Martínez\n");
        let (code, out) = exec("preparar", &cmd);
        println!("--- preparar (1)\n{out}");
        assert_eq!(code, Some(0));
        assert!(states(&out).contains(&("CREADO".into(), "identificacion.txt".into())));
        let (code, out) = exec("preparar2", &cmd);
        println!("--- preparar (2)\n{out}");
        assert_eq!(code, Some(0));
        assert!(states(&out).iter().all(|(e, _)| e == "EXISTE"));

        let (_, out) = exec("verificar", &a.verify_folder(base, "AMartinez"));
        println!("--- verificar\n{out}");
        assert_eq!(states(&out).iter().filter(|(e, _)| e == "OK").count(), 8);

        let line = "\"S1\",\"op-123\",\"AMartinez\",\"raspi01\",\"2026\",\"7 Prueba ñ; rm -rf /\",\"\",\"\",\"\",\"completado\",\"si\",\"\",\"\"\n";
        let (code, _) = exec("agregar", &a.append_activity(base, "AMartinez", line));
        assert_eq!(code, Some(0));
        assert_eq!(exec("buscar", &a.activity_contains(base, "AMartinez", "op-123")).0, Some(0));
        assert_eq!(exec("buscar2", &a.activity_contains(base, "AMartinez", "op-999")).0, Some(1));

        let (_, csv) = run("wsl.exe", &["-e", "cat", "/tmp/noctis-prueba/AMartinez/actividad.csv"], None);
        println!("--- actividad.csv\n{csv}");
        assert!(csv.starts_with(ACTIVITY_HEADER));
        assert!(csv.contains("rm -rf /"), "el texto se guarda como dato, no se ejecuta");

        // Ruta base sin permiso (raíz): debe pedir privilegios, no fallar en silencio.
        let (code, out) = exec("sinpermiso", &a.prepare_folder("/proc/noctis", "AMartinez", "x"));
        println!("--- sin permiso\n{out}");
        assert_eq!(code, Some(4));
        assert!(states(&out).contains(&("NECESITA_PRIVILEGIOS".into(), ".".into())));
        let _ = run("wsl.exe", &["-e", "rm", "-rf", base], None);
    }
}

/// Ciclo real de respaldo y restauración con los scripts de cada plataforma (carpetas temporales).
#[cfg(all(test, windows))]
mod local_backup_tests {
    use super::*;
    use crate::files::{compare, parse_hash, parse_hash_tree, FileCheck};
    use std::process::{Command, Stdio};

    fn run(program: &str, args: &[&str]) -> (Option<i32>, String, String) {
        let out = Command::new(program).args(args).stdin(Stdio::null()).output().expect("no se pudo lanzar el proceso");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    #[test]
    #[ignore = "ejecuta PowerShell local en NOCTIS_TEST_BASE"]
    fn local_windows_backup_cycle() {
        let base = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let root = format!("{base}\\AMartinez");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(format!("{root}\\Archivos\\sub carpeta")).unwrap();
        std::fs::create_dir_all(format!("{root}\\Respaldos")).unwrap();
        std::fs::write(format!("{root}\\Archivos\\informe final.txt"), "Alonso Martínez — práctica").unwrap();
        std::fs::write(format!("{root}\\Archivos\\vacio.txt"), "").unwrap();
        std::fs::write(format!("{root}\\Archivos\\sub carpeta\\datos.bin"), vec![7u8; 100_000]).unwrap();
        std::fs::write(format!("{root}\\Respaldos\\viejo.zip"), "no debe incluirse").unwrap();
        let w = WindowsAdapter;
        let ps = |cmd: &RemoteCommand| run("cmd", &["/C", &cmd.command]);

        let (code, out, err) = ps(&w.hash_tree(&root, true));
        assert_eq!(code, Some(0), "{err}");
        let manifest = parse_hash_tree(Platform::Windows, &out).unwrap();
        println!("manifiesto: {:?}", manifest.iter().map(|e| (&e.ruta, e.bytes)).collect::<Vec<_>>());
        assert_eq!(manifest.len(), 3, "excluye Respaldos");
        assert!(manifest.iter().all(|e| !e.ruta.starts_with("Respaldos")));

        let archive = format!("{root}\\Respaldos\\respaldo_raiz.zip");
        let (code, out, err) = ps(&w.backup_create(&root, &archive, true));
        assert_eq!(code, Some(0), "{out} {err}");
        let (code, out, _) = ps(&w.backup_create(&root, &archive, true));
        assert_eq!((code, out.trim()), (Some(3), "EXISTE"), "no sobrescribe un respaldo existente");

        let target = format!("{root}\\Restaurados\\respaldo_raiz_prueba");
        let (code, out, err) = ps(&w.backup_restore(&archive, &target));
        assert_eq!(code, Some(0), "{out} {err}");
        let (_, out, _) = ps(&w.hash_tree(&target, false));
        let restored = parse_hash_tree(Platform::Windows, &out).unwrap();
        let cmp = compare(&manifest, &restored);
        println!("comparación: {:?}", cmp.iter().map(|c| (&c.ruta, c.estado)).collect::<Vec<_>>());
        assert!(cmp.iter().all(|c| c.estado == FileCheck::Coincide));

        let src = format!("{root}\\Archivos\\informe final.txt");
        let (code, out, _) = ps(&w.copy_file(&src, &format!("{root}\\Archivos\\vacio.txt")));
        assert_eq!((code, out.trim()), (Some(3), "EXISTE"), "colisión detectada");
        let dst = format!("{root}\\Archivos\\informe final (copia 1).txt");
        assert_eq!(ps(&w.copy_file(&src, &dst)).0, Some(0));
        let h1 = parse_hash(&ps(&w.hash_file(&src)).1).unwrap();
        let h2 = parse_hash(&ps(&w.hash_file(&dst)).1).unwrap();
        assert_eq!(h1, h2);
        assert_eq!(h1, manifest.iter().find(|e| e.ruta == "Archivos/informe final.txt").unwrap().sha256);
    }

    #[test]
    #[ignore = "ejecuta sh en WSL dentro de /tmp"]
    fn local_linux_backup_cycle() {
        let script_dir = std::env::var("NOCTIS_TEST_BASE").expect("define NOCTIS_TEST_BASE");
        let l = LinuxAdapter;
        let root = "/tmp/noctis-respaldo/AMartinez";
        let sh = |name: &str, cmd: &RemoteCommand| {
            let file = std::path::Path::new(&script_dir).join(format!("{name}.sh"));
            std::fs::write(&file, &cmd.command).unwrap();
            let wsl = format!("/mnt/{}/{}", script_dir[..1].to_lowercase(), file.to_string_lossy()[3..].replace('\\', "/"));
            run("wsl.exe", &["-e", "sh", &wsl])
        };
        let setup = RemoteCommand {
            instruccion: String::new(),
            command: format!(
                "rm -rf /tmp/noctis-respaldo; mkdir -p '{root}/Archivos/sub carpeta' '{root}/Respaldos'; printf 'Alonso Martínez' > '{root}/Archivos/informe final.txt'; : > '{root}/Archivos/vacio.txt'; head -c 100000 /dev/zero > '{root}/Archivos/sub carpeta/datos.bin'; echo viejo > '{root}/Respaldos/viejo.tar.gz'"
            ),
            stdin: None,
        };
        assert_eq!(sh("setup", &setup).0, Some(0));

        let (code, out, err) = sh("tree", &l.hash_tree(root, true));
        assert_eq!(code, Some(0), "{err}");
        let manifest = parse_hash_tree(Platform::Linux, &out).unwrap();
        println!("manifiesto: {:?}", manifest.iter().map(|e| (&e.ruta, e.bytes)).collect::<Vec<_>>());
        assert_eq!(manifest.len(), 3, "excluye Respaldos");

        let archive = format!("{root}/Respaldos/respaldo_raiz.tar.gz");
        let (code, out, err) = sh("backup", &l.backup_create(root, &archive, true));
        assert_eq!(code, Some(0), "{out} {err}");
        assert_eq!(sh("backup2", &l.backup_create(root, &archive, true)).0, Some(3));

        let target = format!("{root}/Restaurados/respaldo_raiz_prueba");
        let (code, out, err) = sh("restore", &l.backup_restore(&archive, &target));
        assert_eq!(code, Some(0), "{out} {err}");
        let restored = parse_hash_tree(Platform::Linux, &sh("tree2", &l.hash_tree(&target, false)).1).unwrap();
        let cmp = compare(&manifest, &restored);
        println!("comparación: {:?}", cmp.iter().map(|c| (&c.ruta, c.estado)).collect::<Vec<_>>());
        assert!(cmp.iter().all(|c| c.estado == FileCheck::Coincide));

        let src = format!("{root}/Archivos/informe final.txt");
        assert_eq!(sh("copy1", &l.copy_file(&src, &format!("{root}/Archivos/vacio.txt"))).0, Some(3));
        let dst = format!("{root}/Archivos/informe final (copia 1).txt");
        assert_eq!(sh("copy2", &l.copy_file(&src, &dst)).0, Some(0));
        assert_eq!(parse_hash(&sh("h1", &l.hash_file(&src)).1), parse_hash(&sh("h2", &l.hash_file(&dst)).1));
        let _ = run("wsl.exe", &["-e", "rm", "-rf", "/tmp/noctis-respaldo"]);
    }
}
