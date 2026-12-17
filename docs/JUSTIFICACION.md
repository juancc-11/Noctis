# Noctis — Justificación técnica y uso de IA

## 1. Tecnologías

| Elección | Motivo |
|---|---|
| **Tauri v2** | Un solo código fuente para Windows y Linux. Los instaladores son pequeños y usan el WebView del sistema. El *backend* nativo puede abrir *sockets* y procesos, algo que una aplicación web no puede hacer |
| **Rust** (*backend*) | Seguridad de memoria. Concurrencia asíncrona (`tokio`) con *timeouts* y cancelación reales, de modo que la UI nunca se bloquea |
| **React + TypeScript** (*frontend*) | Interfaz por componentes con tipos compartidos con los comandos de Tauri (`invoke` y `listen` tipados) |
| **SSH/SFTP** (`russh`, `russh-sftp`) | Es el acceso estándar a Debian (puerto 22). Se implementa en Rust puro, sin depender de un `ssh.exe` externo, y verifica la huella del equipo (*known_hosts*) |
| **WinRM/PSRP** | BOSGAME solo expone 445, 5985 y 18080, y no tiene SSH. En Windows se usa `New-PSSession -Authentication Negotiate` del propio sistema, que cifra el tráfico sobre HTTP. En Linux se usa `pypsrp` con NTLM y cifrado obligatorio |
| **SMB** | Es el puerto 445 de BOSGAME y da acceso a los recursos `Laboratorio` y `EvaluacionSemestral`. En Windows se usa la API nativa (`WNetAddConnection2W`) y en Linux `smbprotocol` |
| **SHA-256** (`sha2`) | Permite verificar la integridad de cada transferencia, copia y restauración |

## 2. Dependencias principales

**Rust:**

| Dependencia | Uso |
|---|---|
| `tauri` 2 | Aplicación |
| `tokio` | Ejecución asíncrona |
| `russh` 0.65 | Cliente SSH |
| `russh-sftp` 4 | SFTP |
| `zeroize` | Borrado de secretos en memoria |
| `sha2` | Sumas SHA-256 |
| `serde` y `serde_json` | Serialización |
| `chrono` | Fechas |
| `uuid` | Identificadores |
| `base64` | Codificación de plantillas de PowerShell |
| `tokio-util` | Cancelación |
| `tauri-plugin-dialog` | Diálogos de archivo |
| `windows-sys` | Solo en Windows: IP Helper, WNet y espacio en disco |

**Frontend:**

| Dependencia | Uso |
|---|---|
| `react` 18 | Interfaz |
| `@tauri-apps/api` 2 | Puente con el *backend* |
| `@tauri-apps/plugin-dialog` | Diálogos de archivo |
| `lucide-react` | Iconos |
| `vite` y `typescript` | Compilación |

**Cliente Linux, solo para BOSGAME:** Python 3 con `pypsrp` y `smbprotocol`.

## 3. Decisiones de diseño relevantes
- **Contrato uniforme:** cada operación devuelve `destino`, `estado`, `resultado`, `error` y `tiempo`.
- **Plantillas controladas:** las órdenes remotas son plantillas fijas en el código. Los argumentos se validan (nombres de servicio, rutas e identificadores) y se citan; nunca se concatena texto libre.
- **Elevación en Linux:** sin `sh -c`. Se usa `systemctl` directo, después `sudo -n` y por último `sudo -S` con la contraseña de la sesión enviada por stdin. Así funciona con una regla de *sudoers* restringida al servicio de práctica.
- **Rutas:** las rutas se canonizan, se rechazan `..`, los enlaces simbólicos y las *junctions* (atributo de *reparse point*), y se exige quedarse dentro de `<base>\<ID>`.
- **Cola pendiente:** si falla el registro remoto, la evidencia queda en local y se sincroniza después con un identificador único, sin duplicarse.
- **Acción 32 (diagnóstico guiado):** está implementada pero oculta (`DIAGNOSTICO_GUIADO = false`), porque no forma parte de las 31 acciones evaluadas y modifica la configuración del equipo.

## 4. Uso de inteligencia artificial

Durante el desarrollo se usó **Claude Code** (Anthropic) como asistente de programación.

**Para qué se usó:**
- Revisar la conformidad del proyecto con el *Manual Semestral*.
- Proponer y escribir código de las capas de transporte (WinRM/PSRP y SMB).
- Endurecer la seguridad (elevación sin `sh -c`, CSP y rechazo de *junctions*).
- Escribir pruebas automáticas.
- Redactar esta documentación.

**Cómo se controló:**
- Cada cambio se compiló y se probó (`cargo test`, `cargo clippy`, `tsc`).
- El estudiante revisó y aprobó el plan de cada fase antes de implementarla.
- Los requisitos de seguridad del manual se tradujeron en reglas explícitas que el asistente debía seguir (`CLAUDE.md`).
- El cliente se compiló y se probó en Windows y en Linux (Debian 13). La ruta SMB desde Linux se probó contra un servidor Samba real. Esa prueba encontró y permitió corregir un fallo: las operaciones no reutilizaban la sesión autenticada.
- Lo que no pudo verificarse sin el laboratorio real (sesión WinRM y autenticación SMB contra BOSGAME-SRV) se marca así en la matriz de pruebas y se valida en el laboratorio.

**Responsabilidad:** el estudiante entiende el funcionamiento de cada módulo y responde por el resultado entregado.
