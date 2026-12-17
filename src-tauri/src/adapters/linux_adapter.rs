//! Adaptador Linux (Raspberry Pi OS / Debian): `sh` con argumentos posicionales citados.

use super::{PlatformAdapter, RemoteCommand, ACTIVITY_HEADER};

pub struct LinuxAdapter;

/// Cita un valor para `sh` entre comillas simples.
pub fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// `sh -c '<script>' noctis arg1 arg2…`: los valores llegan como $1, $2… y nunca se evalúan como código.
pub(crate) fn sh_script(script: &str, args: &[&str]) -> String {
    let mut command = format!("sh -c {} noctis", sh_quote(script));
    for arg in args {
        command.push(' ');
        command.push_str(&sh_quote(arg));
    }
    command
}

const PREPARE: &str = r#"D=$1
if [ ! -d "$D" ]; then
  if mkdir -p -- "$D" 2>/dev/null; then echo "CREADO|."; else echo "NECESITA_PRIVILEGIOS|."; cat >/dev/null; exit 4; fi
else
  echo "EXISTE|."
fi
if [ ! -w "$D" ]; then echo "NECESITA_PRIVILEGIOS|."; cat >/dev/null; exit 4; fi
R=0
for s in Archivos Respaldos Restaurados Evidencias Informes Temporales; do
  if [ -d "$D/$s" ]; then echo "EXISTE|$s"
  elif mkdir -- "$D/$s" 2>/dev/null; then echo "CREADO|$s"
  else echo "FALLO|$s|sin permiso de escritura"; R=1; fi
done
if [ -e "$D/identificacion.txt" ]; then echo "EXISTE|identificacion.txt"; cat >/dev/null
elif cat > "$D/identificacion.txt" 2>/dev/null; then echo "CREADO|identificacion.txt"
else echo "FALLO|identificacion.txt|no se pudo escribir"; R=1; fi
if [ -e "$D/actividad.csv" ]; then echo "EXISTE|actividad.csv"
elif printf '%s\n' "$2" > "$D/actividad.csv" 2>/dev/null; then echo "CREADO|actividad.csv"
else echo "FALLO|actividad.csv|no se pudo escribir"; R=1; fi
exit $R"#;

const PRIVILEGED: &str = r#"D=$1; U=$2
mkdir -p -- "$D" && chown -- "$U" "$D" || exit 5
for x in Archivos Respaldos Restaurados Evidencias Informes Temporales identificacion.txt actividad.csv; do
  if [ -e "$D/$x" ]; then chown -- "$U" "$D/$x" || exit 5; fi
done
echo "PRIVILEGIOS_OK|.""#;

const VERIFY: &str = r#"D=$1
for x in . Archivos Respaldos Restaurados Evidencias Informes Temporales identificacion.txt actividad.csv; do
  if [ -e "$D/$x" ]; then echo "OK|$x"; else echo "NO|$x"; fi
done
if [ -w "$D/actividad.csv" ]; then echo "ESCRIBIBLE|actividad.csv"; else echo "NO_ESCRIBIBLE|actividad.csv"; fi"#;

const INFO: &str = r#"echo "nombre=$(hostname)"
if [ -r /etc/os-release ]; then . /etc/os-release; fi
echo "sistema=${PRETTY_NAME:-}"
echo "version=$(uname -r)"
echo "arquitectura=$(uname -m)"
m=$(LC_ALL=C lscpu 2>/dev/null | sed -n 's/^Model name:[[:space:]]*//p' | head -n 1)
[ -z "$m" ] && m=$(sed -n 's/^model name[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)
echo "procesador=$m"
if [ -r /proc/device-tree/model ]; then echo "modelo=$(tr -d '\000' < /proc/device-tree/model)"; else echo "modelo="; fi
echo "nucleos=$(nproc 2>/dev/null)"
echo "memoria_kib=$(sed -n 's/^MemTotal:[[:space:]]*\([0-9]*\).*/\1/p' /proc/meminfo)""#;

const CPU: &str = r#"head -n 1 /proc/stat
sleep "$1"
head -n 1 /proc/stat
echo "carga $(cut -d ' ' -f 1-3 /proc/loadavg)"
echo "nucleos $(nproc)"
echo "clk $(getconf CLK_TCK)""#;

const STORAGE: &str = "LC_ALL=C df -P -B1 -T -x tmpfs -x devtmpfs -x squashfs -x overlay -x efivarfs";

const PROCESSES: &str = r##"s() { cat /proc/[0-9]*/stat 2>/dev/null | awk '{ p = $1; sub(/^[0-9]+ \(.*\) /, ""); print p, $12 + $13 }'; }
echo "#A"; s; U0=$(cut -d ' ' -f 1 /proc/uptime)
sleep "$1"
echo "#B"; s; U1=$(cut -d ' ' -f 1 /proc/uptime)
echo "#M $(getconf CLK_TCK) $(nproc) $U0 $U1"
echo "#P"; ps -eo pid=,user=,rss=,comm="##;

const NETWORK: &str = r##"echo "#ADDR"; ip -j addr
echo; echo "#ROUTE"; ip -j route show default
echo; echo "#ROUTE6"; ip -j -6 route show default 2>/dev/null
echo; echo "#DNS"
if command -v resolvectl >/dev/null 2>&1 && resolvectl dns >/dev/null 2>&1; then resolvectl dns; else grep '^nameserver' /etc/resolv.conf; fi"##;

const SERVICE_PROPS: &str = "Id,Description,LoadState,ActiveState,SubState,UnitFileState,MainPID,MemoryCurrent";

const SERVICES: &str = r##"U=$(systemctl list-units --type=service --all --no-legend --no-pager --plain | awk '{ if ($1 == "●") print $2; else print $1 }')
[ -n "$U" ] && systemctl show --no-pager -p "$1" $U"##;

const TREE: &str = r##"D=$1; M=$2
cd -- "$D" || exit 2
if [ "$M" = raiz ]; then set -- ! -path './Respaldos/*' ! -path './Restaurados/*' ! -path './Restauraciones/*'; else set --; fi
echo "#TAM"; find . -type f "$@" -printf '%s\t%P\n'
echo "#SHA"; find . -type f "$@" -print0 | xargs -0 -r sha256sum --"##;

const BACKUP: &str = r#"D=$1; A=$2; M=$3
cd -- "$D" || exit 2
if [ -e "$A" ]; then echo EXISTE; exit 3; fi
if [ "$M" = raiz ]; then tar -czf "$A" --exclude=./Respaldos --exclude=./Restaurados --exclude=./Restauraciones . ; else tar -czf "$A" . ; fi
R=$?; if [ $R -le 1 ] && [ -s "$A" ]; then echo CREADO; exit 0; fi; exit $R"#;

const PROCESS_BY_PID: &str = r##"P=$1
if ! ps -p "$P" >/dev/null 2>&1; then echo "NOEXISTE|$P"; exit 3; fi
echo "#PROCESO"; ps -o pid=,ppid=,user=,etime=,args= -p "$P"
echo "#UNIDAD"; sed -n 's|.*/\([^/]*\.service\).*|\1|p' "/proc/$P/cgroup" 2>/dev/null | head -n 1
echo "#PUERTOS"; (sudo -n ss -ltnpH 2>/dev/null || ss -ltnpH) | grep "pid=$P," || true"##;

fn seconds_arg(sample_ms: u64) -> String {
    format!("{}.{:03}", sample_ms / 1000, sample_ms % 1000)
}

fn plain(command: String) -> RemoteCommand {
    RemoteCommand { instruccion: command.clone(), command, stdin: None }
}

impl PlatformAdapter for LinuxAdapter {
    fn student_dir(&self, base: &str, id: &str) -> String {
        format!("{}/{}", base.trim_end_matches('/'), id)
    }

    fn identity(&self) -> RemoteCommand {
        let command = "hostname; uname -sr".to_string();
        RemoteCommand { instruccion: command.clone(), command, stdin: None }
    }

    fn os_matches(&self, os_line: &str) -> bool {
        os_line.trim_start().starts_with("Linux")
    }

    fn prepare_folder(&self, base: &str, id: &str, identificacion: &str) -> RemoteCommand {
        let dir = self.student_dir(base, id);
        let command = sh_script(PREPARE, &[&dir, ACTIVITY_HEADER]);
        RemoteCommand {
            instruccion: format!("{command}\n# identificacion.txt se envía por la entrada estándar"),
            command,
            stdin: Some(identificacion.as_bytes().to_vec()),
        }
    }

    fn prepare_folder_privileged(&self, base: &str, id: &str, user: &str, password: Option<&str>) -> Option<RemoteCommand> {
        let dir = self.student_dir(base, id);
        let inner = sh_script(PRIVILEGED, &[&dir, user]);
        Some(match password {
            None => {
                let command = format!("sudo -n -- {inner}");
                RemoteCommand { instruccion: command.clone(), command, stdin: None }
            }
            // La contraseña viaja por la entrada estándar de sudo; jamás en la orden ni en el registro.
            Some(secret) => {
                let command = format!("sudo -S -p '' -- {inner}");
                RemoteCommand {
                    instruccion: format!("{command}\n# contraseña de sudo enviada por la entrada estándar (no se registra)"),
                    command,
                    stdin: Some(format!("{secret}\n").into_bytes()),
                }
            }
        })
    }

    fn verify_folder(&self, base: &str, id: &str) -> RemoteCommand {
        let command = sh_script(VERIFY, &[&self.student_dir(base, id)]);
        RemoteCommand { instruccion: command.clone(), command, stdin: None }
    }

    fn append_activity(&self, base: &str, id: &str, lines: &str) -> RemoteCommand {
        let file = format!("{}/actividad.csv", self.student_dir(base, id));
        let command = sh_script(r#"cat >> "$1""#, &[&file]);
        RemoteCommand {
            instruccion: format!("{command}\n# registro enviado por la entrada estándar"),
            command,
            stdin: Some(lines.as_bytes().to_vec()),
        }
    }

    fn activity_contains(&self, base: &str, id: &str, operation_id: &str) -> RemoteCommand {
        let file = format!("{}/actividad.csv", self.student_dir(base, id));
        let command = sh_script(r#"grep -qF -- "$2" "$1""#, &[&file, operation_id]);
        RemoteCommand { instruccion: command.clone(), command, stdin: None }
    }

    fn device_info(&self) -> RemoteCommand {
        plain(sh_script(INFO, &[]))
    }

    fn cpu(&self, sample_ms: u64) -> RemoteCommand {
        plain(sh_script(CPU, &[&seconds_arg(sample_ms)]))
    }

    fn memory(&self) -> RemoteCommand {
        plain("cat /proc/meminfo".to_string())
    }

    fn storage(&self) -> RemoteCommand {
        plain(STORAGE.to_string())
    }

    fn processes(&self, sample_ms: u64) -> RemoteCommand {
        plain(sh_script(PROCESSES, &[&seconds_arg(sample_ms)]))
    }

    fn network_config(&self) -> RemoteCommand {
        plain(sh_script(NETWORK, &[]))
    }

    fn services(&self) -> RemoteCommand {
        plain(sh_script(SERVICES, &[SERVICE_PROPS]))
    }

    fn service_status(&self, name: &str) -> RemoteCommand {
        plain(sh_script(r#"systemctl show --no-pager -p "$1" -- "$2""#, &[SERVICE_PROPS, name]))
    }

    fn hash_file(&self, path: &str) -> RemoteCommand {
        plain(sh_script(r#"sha256sum -- "$1""#, &[path]))
    }

    fn copy_file(&self, src: &str, dst: &str) -> RemoteCommand {
        plain(sh_script(r#"if [ -e "$2" ]; then echo EXISTE; exit 3; fi; cp -p -- "$1" "$2" && echo COPIADO"#, &[src, dst]))
    }

    fn hash_tree(&self, dir: &str, raiz: bool) -> RemoteCommand {
        plain(sh_script(TREE, &[dir, if raiz { "raiz" } else { "carpeta" }]))
    }

    fn backup_create(&self, dir: &str, archive: &str, raiz: bool) -> RemoteCommand {
        plain(sh_script(BACKUP, &[dir, archive, if raiz { "raiz" } else { "carpeta" }]))
    }

    fn backup_restore(&self, archive: &str, target: &str) -> RemoteCommand {
        plain(sh_script(r#"mkdir -p -- "$2" && tar -xzf "$1" -C "$2" && echo RESTAURADO"#, &[archive, target]))
    }

    fn backup_extension(&self) -> &'static str {
        "tar.gz"
    }

    fn listening_ports(&self, priv_mode: Option<Option<&str>>) -> RemoteCommand {
        match priv_mode {
            None => plain("ss -ltnpH".to_string()),
            Some(None) => plain("sudo -n -- ss -ltnpH".to_string()),
            Some(Some(secret)) => {
                let command = "sudo -S -p '' -- ss -ltnpH".to_string();
                RemoteCommand {
                    instruccion: format!("{command}\n# contraseña de sudo enviada por la entrada estándar (no se registra)"),
                    command,
                    stdin: Some(format!("{secret}\n").into_bytes()),
                }
            }
        }
    }

    fn process_by_pid(&self, pid: u32) -> RemoteCommand {
        plain(sh_script(PROCESS_BY_PID, &[&pid.to_string()]))
    }

    fn service_details(&self, name: &str) -> RemoteCommand {
        plain(sh_script(
            r#"systemctl show --no-pager -p Id,Description,LoadState,ActiveState,SubState,MainPID,Restart,RestartUSec,ExecStart -- "$1""#,
            &[name],
        ))
    }

    fn kill_process(&self, pid: u32, password: Option<&str>) -> RemoteCommand {
        let inner = sh_script(r#"kill -TERM -- "$1" && echo TERMINADO"#, &[&pid.to_string()]);
        match password {
            None => plain(format!("sudo -n -- {inner}")),
            Some(secret) => {
                let command = format!("sudo -S -p '' -- {inner}");
                RemoteCommand {
                    instruccion: format!("{command}\n# contraseña de sudo enviada por la entrada estándar (no se registra)"),
                    command,
                    stdin: Some(format!("{secret}\n").into_bytes()),
                }
            }
        }
    }

    fn service_control(&self, name: &str, action: crate::services::ServiceAction, elevation: crate::services::Elevation<'_>) -> RemoteCommand {
        use crate::services::Elevation;
        // Nombre ya validado (sin espacios, comillas ni guion inicial) y además citado.
        let args = format!("{} {}", action.verb_linux(), sh_quote(name));
        match elevation {
            Elevation::Ninguna => plain(format!("systemctl --no-ask-password {args}")),
            Elevation::SudoSinClave => plain(format!("sudo -n systemctl {args}")),
            // La contraseña viaja por la entrada estándar de sudo; jamás en la orden ni en el registro.
            Elevation::SudoConClave(secret) => {
                let command = format!("sudo -S -p '' systemctl {args}");
                RemoteCommand {
                    instruccion: format!("{command}\n# contraseña de sudo enviada por la entrada estándar (no se registra)"),
                    command,
                    stdin: Some(format!("{secret}\n").into_bytes()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_neutralizes_injection() {
        assert_eq!(sh_quote("a'b"), "'a'\\''b'");
        let cmd = sh_script("echo \"$1\"", &["x'; rm -rf / #"]);
        assert!(cmd.ends_with("'x'\\''; rm -rf / #'"));
    }
}
