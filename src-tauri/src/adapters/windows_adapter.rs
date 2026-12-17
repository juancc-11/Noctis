//! Adaptador Windows (OpenSSH Server): scripts de PowerShell enviados con `-EncodedCommand`,
//! así funcionan igual si el shell predeterminado de OpenSSH es cmd o PowerShell.
//! Los datos libres se incrustan en base64 (alfabeto seguro) y se decodifican como UTF-8.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

use super::{PlatformAdapter, RemoteCommand, ACTIVITY_HEADER};

pub struct WindowsAdapter;

/// Límite práctico de una línea de órdenes de cmd.exe (8191) con margen.
const MAX_COMMAND_LEN: usize = 8000;

const PRELUDE: &str = "$ProgressPreference='SilentlyContinue'\n\
try { [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false) } catch {}\n\
$utf8 = [Text.UTF8Encoding]::new($false)\n";

/// Literal de PowerShell entre comillas simples.
pub fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn b64_literal(data: &str) -> String {
    format!("$utf8.GetString([Convert]::FromBase64String('{}'))", B64.encode(data.as_bytes()))
}

/// Construye la orden final. `display` es el script legible (sin el contenido codificado).
fn powershell(script: &str, display: &str) -> RemoteCommand {
    let full = format!("{PRELUDE}{script}");
    let utf16: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let command = format!(
        "powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        B64.encode(utf16)
    );
    RemoteCommand {
        instruccion: format!("powershell.exe -NoProfile -NonInteractive -EncodedCommand <script>\n{display}"),
        command,
        stdin: None,
    }
}

fn data_marker(bytes: usize) -> String {
    format!("<{bytes} bytes codificados en base64>")
}

const WIN_INFO: &str = r#"$os = Get-CimInstance Win32_OperatingSystem
$cs = Get-CimInstance Win32_ComputerSystem
$cpu = @(Get-CimInstance Win32_Processor)[0]
ConvertTo-Json -Compress -InputObject @{
  nombre = $env:COMPUTERNAME; sistema = $os.Caption; version = "$($os.Version) (build $($os.BuildNumber))"
  arquitectura = $os.OSArchitecture; procesador = $cpu.Name; nucleos = [Environment]::ProcessorCount
  memoria = [int64]$cs.TotalPhysicalMemory; modelo = "$($cs.Manufacturer) $($cs.Model)".Trim()
}"#;

/// GetSystemTimes (kernel32): tiempo inactivo, de núcleo (incluye inactivo) y de usuario.
/// No depende de los contadores de rendimiento de WMI, que pueden faltar en algunos equipos.
const WIN_CPU: &str = r#"if (-not ('NoctisCpu' -as [type])) {
  Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class NoctisCpu {
  [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out long idle, out long kernel, out long user);
  public static string Sample() { long i, k, u; GetSystemTimes(out i, out k, out u); return i + " " + k + " " + u; }
}
'@
}
"muestra $([NoctisCpu]::Sample()) $([Diagnostics.Stopwatch]::GetTimestamp())"
Start-Sleep -Milliseconds __MS__
"muestra $([NoctisCpu]::Sample()) $([Diagnostics.Stopwatch]::GetTimestamp())"
"frecuencia $([Diagnostics.Stopwatch]::Frequency)"
"nucleos $([Environment]::ProcessorCount)""#;

/// Disponible = GlobalMemoryStatusEx.ullAvailPhys (libre + en espera reutilizable).
const WIN_MEMORY: &str = r#"Add-Type -AssemblyName Microsoft.VisualBasic
$ci = New-Object Microsoft.VisualBasic.Devices.ComputerInfo
$os = Get-CimInstance Win32_OperatingSystem
ConvertTo-Json -Compress -InputObject @{
  total = [int64]$ci.TotalPhysicalMemory; disponible = [int64]$ci.AvailablePhysicalMemory
  libre = [int64]$os.FreePhysicalMemory * 1024
  swapTotal = [int64]$os.SizeStoredInPagingFiles * 1024; swapLibre = [int64]$os.FreeSpaceInPagingFiles * 1024
}"#;

const WIN_STORAGE: &str = r#"$d = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' | ForEach-Object {
  @{ ubicacion = $_.DeviceID; etiqueta = $_.VolumeName; tipo = $_.FileSystem; total = [int64]$_.Size; libre = [int64]$_.FreeSpace }
})
ConvertTo-Json -Compress -Depth 3 -InputObject $d"#;

/// Dos lecturas de TotalProcessorTime; los procesos protegidos devuelven $null (requieren permisos).
/// Procesos sin abrir cada uno (abrir procesos protegidos tarda varios segundos en algunos equipos):
/// una sola llamada a NtQuerySystemInformation(SystemProcessInformation) da nombre, tiempo de CPU
/// (usuario + núcleo) y conjunto de trabajo de todos. CPU % = Δtiempo / (intervalo × núcleos).
const WIN_PROCESSES: &str = r#"$n = [Environment]::ProcessorCount
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class NoctisNtProc {
  [DllImport("ntdll.dll")] static extern int NtQuerySystemInformation(int c, IntPtr b, int l, out int r);
  public sealed class P { public long Pid; public string Name; public long Cpu; public long Ws; }
  public static List<P> Snap() {
    if (IntPtr.Size != 8) throw new PlatformNotSupportedException("Se requiere PowerShell de 64 bits.");
    int len = 1 << 20;
    while (true) {
      IntPtr buf = Marshal.AllocHGlobal(len);
      try {
        int ret; int st = NtQuerySystemInformation(5, buf, len, out ret);
        if (st == unchecked((int)0xC0000004)) { len = Math.Max(len * 2, ret + 65536); continue; }
        if (st != 0) throw new InvalidOperationException("NtQuerySystemInformation " + st.ToString("X"));
        var list = new List<P>(); long off = 0;
        while (true) {
          IntPtr e = new IntPtr(buf.ToInt64() + off);
          int next = Marshal.ReadInt32(e, 0);
          int nlen = Marshal.ReadInt16(e, 56) & 0xFFFF; IntPtr nbuf = Marshal.ReadIntPtr(e, 64);
          long pid = Marshal.ReadIntPtr(e, 80).ToInt64();
          string name = nbuf == IntPtr.Zero ? "System" : Marshal.PtrToStringUni(nbuf, nlen / 2);
          if (name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) name = name.Substring(0, name.Length - 4);
          list.Add(new P { Pid = pid, Name = name, Cpu = Marshal.ReadInt64(e, 40) + Marshal.ReadInt64(e, 48), Ws = Marshal.ReadIntPtr(e, 144).ToInt64() });
          if (next == 0) break;
          off += next;
        }
        return list;
      } finally { Marshal.FreeHGlobal(buf); }
    }
  }
}
'@
$users = @{}; try { Get-Process -IncludeUserName -ErrorAction Stop | ForEach-Object { $users[[int64]$_.Id] = $_.UserName } } catch {}
$a = @{}; foreach ($p in [NoctisNtProc]::Snap()) { $a[$p.Pid] = $p.Cpu }
$w = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Milliseconds __MS__
$procs = [NoctisNtProc]::Snap()
$el = $w.Elapsed.TotalSeconds
$list = @($procs | Where-Object { $_.Pid -ne 0 } | ForEach-Object {
  $c0 = $a[$_.Pid]
  $cpu = if ($c0 -ne $null) { [math]::Round(100 * ($_.Cpu - $c0) / 1e7 / ($el * $n), 2) } else { $null }
  @{ pid = $_.Pid; nombre = $_.Name; usuario = $users[$_.Pid]; cpu = $cpu; memoria = $_.Ws }
})
ConvertTo-Json -Compress -Depth 3 -InputObject @{ intervalo = $el; nucleos = $n; procesos = $list }"#;

const WIN_NETWORK: &str = r#"$list = @([System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() | ForEach-Object {
  $p = $_.GetIPProperties()
  @{
    nombre = $_.Name; descripcion = $_.Description; estado = "$($_.OperationalStatus)"; tipo = "$($_.NetworkInterfaceType)"
    mac = ($_.GetPhysicalAddress().ToString() -replace '(..)(?!$)', '$1:')
    direcciones = @($p.UnicastAddresses | ForEach-Object { @{ ip = $_.Address.ToString(); prefijo = $_.PrefixLength; familia = "$($_.Address.AddressFamily)" } })
    puertas = @($p.GatewayAddresses | ForEach-Object { $_.Address.ToString() })
    dns = @($p.DnsAddresses | ForEach-Object { $_.ToString() })
  }
})
ConvertTo-Json -Compress -Depth 4 -InputObject $list"#;

/// Get-Service consulta al administrador de servicios directamente (no WMI, que puede ser muy lento).
/// `tasklist /svc` relaciona servicio y PID; la memoria es la del proceso (svchost puede ser compartido).
const WIN_SERVICES: &str = r#"$map = @{}
foreach ($l in (tasklist.exe /svc /fo csv /nh)) { $c = $l.Trim('"') -split '","'; if ($c.Count -ge 3) { foreach ($n in ($c[2] -split ',')) { $map[$n.Trim()] = [int]$c[1] } } }
$mem = @{}; Get-Process | ForEach-Object { $mem[$_.Id] = $_.WorkingSet64 }
$svc = @(__SELECT__)
if ($svc.Count -eq 0) { 'NOEXISTE'; exit 0 }
$list = @($svc | ForEach-Object { $p = $map[$_.Name]; @{ nombre = $_.Name; descripcion = $_.DisplayName; estado = "$($_.Status)"; inicio = "$($_.StartType)"; pid = $p; memoria = $(if ($p) { $mem[$p] } else { $null }) } })
ConvertTo-Json -Compress -Depth 3 -InputObject $list"#;

const WIN_TREE: &str = r#"$D = __DIR__; $raiz = __RAIZ__
$base = (Resolve-Path -LiteralPath $D -ErrorAction Stop).ProviderPath.TrimEnd('\') + '\'
$files = @(Get-ChildItem -LiteralPath $D -Recurse -File -Force -ErrorAction Stop | Where-Object { -not $raiz -or ($_.FullName.Substring($base.Length) -notmatch '^(Respaldos|Restaurados|Restauraciones)\\') })
$list = @($files | ForEach-Object { @{ ruta = $_.FullName.Substring($base.Length).Replace('\', '/'); bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower() } })
ConvertTo-Json -Compress -Depth 3 -InputObject $list"#;

const WIN_BACKUP: &str = r#"$D = __DIR__; $A = __ARCHIVE__; $raiz = __RAIZ__
if (Test-Path -LiteralPath $A) { 'EXISTE'; exit 3 }
$items = @(Get-ChildItem -LiteralPath $D -Force -ErrorAction Stop | Where-Object { -not $raiz -or $_.Name -notin 'Respaldos', 'Restaurados', 'Restauraciones' })
if ($items.Count -eq 0) { 'VACIO'; exit 4 }
try { Compress-Archive -LiteralPath $items.FullName -DestinationPath $A -ErrorAction Stop; 'CREADO' } catch { $_.Exception.Message; exit 1 }"#;

/// `netstat -ano` (sin WMI) filtrado a sockets en escucha: dirección remota `0.0.0.0:0` o `[::]:0`.
const WIN_LISTEN: &str = r#"$names = @{}; Get-Process | ForEach-Object { $names[$_.Id] = $_.ProcessName }
foreach ($l in (netstat.exe -ano -p TCP) + (netstat.exe -ano -p TCPv6)) {
  $c = $l.Trim() -split '\s+'
  if ($c.Count -ge 5 -and $c[0] -like 'TCP*' -and ($c[2] -eq '0.0.0.0:0' -or $c[2] -eq '[::]:0')) {
    $id = [int]$c[4]; "L|$($c[1])|$id|$($names[$id])"
  }
}"#;

impl WindowsAdapter {
    /// Comprueba que la orden quepa en la línea de órdenes de Windows.
    pub fn fits(command: &RemoteCommand) -> bool {
        command.command.len() <= MAX_COMMAND_LEN
    }
}

impl PlatformAdapter for WindowsAdapter {
    fn student_dir(&self, base: &str, id: &str) -> String {
        format!("{}\\{}", base.trim_end_matches('\\'), id)
    }

    fn identity(&self) -> RemoteCommand {
        let script = "$env:COMPUTERNAME\n[Environment]::OSVersion.VersionString";
        powershell(script, script)
    }

    fn os_matches(&self, os_line: &str) -> bool {
        os_line.contains("Windows")
    }

    fn prepare_folder(&self, base: &str, id: &str, identificacion: &str) -> RemoteCommand {
        let dir = ps_quote(&self.student_dir(base, id));
        let body = |ident: &str| {
            format!(
                r#"$D = {dir}
$R = 0
if (Test-Path -LiteralPath $D -PathType Container) {{ 'EXISTE|.' }} else {{
  try {{ New-Item -ItemType Directory -Path $D -Force -ErrorAction Stop | Out-Null; 'CREADO|.' }}
  catch {{ 'FALLO|.|' + $_.Exception.Message; exit 3 }}
}}
foreach ($s in 'Archivos','Respaldos','Restaurados','Evidencias','Informes','Temporales') {{
  $p = Join-Path $D $s
  if (Test-Path -LiteralPath $p -PathType Container) {{ "EXISTE|$s" }} else {{
    try {{ New-Item -ItemType Directory -Path $p -ErrorAction Stop | Out-Null; "CREADO|$s" }}
    catch {{ "FALLO|$s|" + $_.Exception.Message; $R = 1 }}
  }}
}}
$f = Join-Path $D 'identificacion.txt'
if (Test-Path -LiteralPath $f) {{ 'EXISTE|identificacion.txt' }} else {{
  try {{ [IO.File]::WriteAllText($f, {ident}, $utf8); 'CREADO|identificacion.txt' }}
  catch {{ 'FALLO|identificacion.txt|' + $_.Exception.Message; $R = 1 }}
}}
$c = Join-Path $D 'actividad.csv'
if (Test-Path -LiteralPath $c) {{ 'EXISTE|actividad.csv' }} else {{
  try {{ [IO.File]::WriteAllText($c, {header} + "`r`n", $utf8); 'CREADO|actividad.csv' }}
  catch {{ 'FALLO|actividad.csv|' + $_.Exception.Message; $R = 1 }}
}}
exit $R"#,
                header = ps_quote(ACTIVITY_HEADER),
            )
        };
        powershell(&body(&b64_literal(identificacion)), &body(&data_marker(identificacion.len())))
    }

    fn prepare_folder_privileged(&self, _: &str, _: &str, _: &str, _: Option<&str>) -> Option<RemoteCommand> {
        // En Windows la cuenta administrativa ya crea la carpeta; no hay paso con sudo.
        None
    }

    fn verify_folder(&self, base: &str, id: &str) -> RemoteCommand {
        let script = format!(
            r#"$D = {}
foreach ($x in '.','Archivos','Respaldos','Restaurados','Evidencias','Informes','Temporales','identificacion.txt','actividad.csv') {{
  $p = if ($x -eq '.') {{ $D }} else {{ Join-Path $D $x }}
  if (Test-Path -LiteralPath $p) {{ "OK|$x" }} else {{ "NO|$x" }}
}}
try {{ [IO.File]::Open((Join-Path $D 'actividad.csv'), 'Append', 'Write').Close(); 'ESCRIBIBLE|actividad.csv' }}
catch {{ 'NO_ESCRIBIBLE|actividad.csv' }}"#,
            ps_quote(&self.student_dir(base, id))
        );
        powershell(&script, &script)
    }

    fn append_activity(&self, base: &str, id: &str, lines: &str) -> RemoteCommand {
        let file = ps_quote(&format!("{}\\actividad.csv", self.student_dir(base, id)));
        let body = |data: &str| format!("[IO.File]::AppendAllText({file}, {data}, $utf8)\n'AGREGADO|actividad.csv'");
        powershell(&body(&b64_literal(lines)), &body(&data_marker(lines.len())))
    }

    fn device_info(&self) -> RemoteCommand {
        powershell(WIN_INFO, WIN_INFO)
    }

    fn cpu(&self, sample_ms: u64) -> RemoteCommand {
        let script = WIN_CPU.replace("__MS__", &sample_ms.to_string());
        powershell(&script, &script)
    }

    fn memory(&self) -> RemoteCommand {
        powershell(WIN_MEMORY, WIN_MEMORY)
    }

    fn storage(&self) -> RemoteCommand {
        powershell(WIN_STORAGE, WIN_STORAGE)
    }

    fn processes(&self, sample_ms: u64) -> RemoteCommand {
        let script = WIN_PROCESSES.replace("__MS__", &sample_ms.to_string());
        powershell(&script, &script)
    }

    fn network_config(&self) -> RemoteCommand {
        powershell(WIN_NETWORK, WIN_NETWORK)
    }

    fn services(&self) -> RemoteCommand {
        let script = WIN_SERVICES.replace("__SELECT__", "Get-Service");
        powershell(&script, &script)
    }

    fn service_status(&self, name: &str) -> RemoteCommand {
        let select = format!("Get-Service -Name {} -ErrorAction SilentlyContinue", ps_quote(name));
        let script = WIN_SERVICES.replace("__SELECT__", &select);
        powershell(&script, &script)
    }

    fn service_control(&self, name: &str, action: crate::services::ServiceAction, _elevation: crate::services::Elevation<'_>) -> RemoteCommand {
        let script = format!(
            "try {{ {} -Name {} -ErrorAction Stop; 'SOLICITUD_ACEPTADA' }} catch {{ $_.Exception.Message; exit 1 }}",
            action.cmdlet_windows(),
            ps_quote(name)
        );
        powershell(&script, &script)
    }

    fn hash_file(&self, path: &str) -> RemoteCommand {
        let script = format!("(Get-FileHash -LiteralPath {} -Algorithm SHA256 -ErrorAction Stop).Hash.ToLower()", ps_quote(path));
        powershell(&script, &script)
    }

    fn copy_file(&self, src: &str, dst: &str) -> RemoteCommand {
        let script = format!(
            "if (Test-Path -LiteralPath {d}) {{ 'EXISTE'; exit 3 }}\ntry {{ Copy-Item -LiteralPath {s} -Destination {d} -ErrorAction Stop; 'COPIADO' }} catch {{ $_.Exception.Message; exit 1 }}",
            s = ps_quote(src),
            d = ps_quote(dst)
        );
        powershell(&script, &script)
    }

    fn hash_tree(&self, dir: &str, raiz: bool) -> RemoteCommand {
        let script = WIN_TREE.replace("__DIR__", &ps_quote(dir)).replace("__RAIZ__", if raiz { "$true" } else { "$false" });
        powershell(&script, &script)
    }

    fn backup_create(&self, dir: &str, archive: &str, raiz: bool) -> RemoteCommand {
        let script = WIN_BACKUP
            .replace("__DIR__", &ps_quote(dir))
            .replace("__ARCHIVE__", &ps_quote(archive))
            .replace("__RAIZ__", if raiz { "$true" } else { "$false" });
        powershell(&script, &script)
    }

    fn backup_restore(&self, archive: &str, target: &str) -> RemoteCommand {
        let script = format!(
            "try {{ New-Item -ItemType Directory -Path {t} -Force | Out-Null; Expand-Archive -LiteralPath {a} -DestinationPath {t} -ErrorAction Stop; 'RESTAURADO' }} catch {{ $_.Exception.Message; exit 1 }}",
            a = ps_quote(archive),
            t = ps_quote(target)
        );
        powershell(&script, &script)
    }

    fn backup_extension(&self) -> &'static str {
        "zip"
    }

    fn listening_ports(&self, _priv_mode: Option<Option<&str>>) -> RemoteCommand {
        powershell(WIN_LISTEN, WIN_LISTEN)
    }

    fn process_by_pid(&self, pid: u32) -> RemoteCommand {
        let script = format!(
            "$p = Get-Process -Id {pid} -ErrorAction SilentlyContinue\nif (-not $p) {{ 'NOEXISTE|{pid}'; exit 3 }}\n'#PROCESO'\n\"$($p.Id) $($p.ProcessName) inicio=$($p.StartTime) ruta=$($p.Path)\"\n'#UNIDAD'\n(tasklist.exe /svc /fi \"PID eq {pid}\" /fo csv /nh)\n'#PUERTOS'\nnetstat.exe -ano -p TCP | Select-String -Pattern '\\s{pid}$'"
        );
        powershell(&script, &script)
    }

    fn service_details(&self, name: &str) -> RemoteCommand {
        let q = ps_quote(name);
        let script = format!(
            "$s = Get-Service -Name {q} -ErrorAction SilentlyContinue\nif (-not $s) {{ 'NOEXISTE'; exit 3 }}\n\"Id=$($s.Name)\"; \"Description=$($s.DisplayName)\"; \"ActiveState=$($s.Status)\"; \"StartType=$($s.StartType)\"\n'#RECUPERACION'\nsc.exe qfailure {q}"
        );
        powershell(&script, &script)
    }

    fn kill_process(&self, pid: u32, _password: Option<&str>) -> RemoteCommand {
        let script = format!("try {{ Stop-Process -Id {pid} -Force -ErrorAction Stop; 'TERMINADO' }} catch {{ $_.Exception.Message; exit 1 }}");
        powershell(&script, &script)
    }

    fn activity_contains(&self, base: &str, id: &str, operation_id: &str) -> RemoteCommand {
        let script = format!(
            "$c = {}\nif ((Test-Path -LiteralPath $c) -and (Select-String -LiteralPath $c -SimpleMatch -Pattern {} -Quiet)) {{ exit 0 }} else {{ exit 1 }}",
            ps_quote(&format!("{}\\actividad.csv", self.student_dir(base, id))),
            ps_quote(operation_id)
        );
        powershell(&script, &script)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_and_size() {
        assert_eq!(ps_quote("a'b"), "'a''b'");
        let cmd = WindowsAdapter.prepare_folder("C:\\Laboratorio", "AMartinez", "Nombre: Alonso Martínez\n");
        assert!(WindowsAdapter::fits(&cmd), "longitud {}", cmd.command.len());
        assert!(!cmd.instruccion.contains("FromBase64String('"));
    }
}
