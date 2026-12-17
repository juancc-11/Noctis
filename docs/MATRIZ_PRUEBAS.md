# Noctis — Matriz de pruebas (31 acciones)

**Estudiante:** Juan Chen · **Cliente:** 192.168.10.139 · **Versión:** 0.1.0

## Laboratorio

| Equipo | IP | Sistema | Conexión en Noctis | Puertos permitidos |
|---|---|---|---|---|
| BOSGAME-SRV | 192.168.10.223 | Windows 11 | WinRM 5985 (comandos) + SMB 445 (archivos) | 445, 5985, 18080 |
| raspi01 | 192.168.10.224 | Debian 13 | SSH 22 (comandos + SFTP) | 22, 18080 |
| raspi02 | 192.168.10.225 | Debian 13 | SSH 22 | 22, 18080 |
| raspi03 | 192.168.10.226 | Debian 13 | SSH 22 | 22, 18080 |

## Cómo leer esta matriz

- **Cliente** indica en qué sistema se ejecuta Noctis: `Win` (Windows 10/11) o `Lin` (Linux).
- **Automática** indica si existe una prueba de `cargo test` que cubre la lógica de la acción. Las pruebas automáticas usan carpetas locales y servidores simulados; **no sustituyen** la prueba en el laboratorio.
- La columna **Resultado** se completa durante la ejecución real: `OK`, `FALLA` (con la descripción) o `N/A`. Cada ejecución también queda registrada en `actividad.csv` y en *Historial e informes*.

## Precondiciones

1. Perfil creado (acción 6) con nombre, grupo e `<ID>`.
2. Los cuatro equipos están registrados (acción 3). BOSGAME-SRV usa la conexión `WinRM` y puerto 5985. Las Raspberry usan `SSH` y puerto 22.
3. En un cliente Windows, BOSGAME-SRV debe estar en TrustedHosts. Si no lo está, Noctis muestra el comando exacto para agregarlo.
4. En un cliente Linux debe existir `~/lab-linux` con `pypsrp` y `smbprotocol` instalados (ver el Manual de usuario, §2).

## Matriz

| # | Acción | Equipo(s) | Procedimiento | Resultado esperado | Verificación | Automática | Win | Lin |
|---|---|---|---|---|---|---|---|---|
| 1 | Ver tus equipos | Todos | Abrir *Panel principal* | Cada equipo muestra tres estados separados (inventario, red y sesión), con texto y color | Un equipo sin ping aparece como "sin respuesta" y **no** como "apagado" | — | | |
| 2 | Resumen de recursos | Conectados | Ejecutar las acciones 9–11 y volver al panel | Aparecen los últimos valores reales de CPU, RAM y disco, con su hora | La hora coincide con la última medición registrada en el historial | — | | |
| 3 | Agregar o editar un equipo | — | Registrar BOSGAME-SRV (WinRM) y raspi01–03 (SSH) | El inventario se guarda en el equipo local | El archivo de inventario **no contiene contraseñas** | Sí | | |
| 4 | Conectarse a un equipo | Cada equipo | Conectar con un usuario restringido | La sesión queda abierta y la barra superior muestra el usuario, la IP y el protocolo | Con una clave errónea aparece "credenciales rechazadas"; con un host inalcanzable aparece "sin respuesta" o "rechazado" | Sí (parcial) | | |
| 5 | Cerrar la conexión | Cada equipo | Pulsar *Desconectar* durante una transferencia | La sesión se cierra y la operación en curso se cancela | El estado pasa a "sin sesión" y la transferencia queda como "cancelada" | — | | |
| 6 | Crear tu perfil | — | Completar nombre, grupo e `<ID>` | El perfil se guarda | Un `<ID>` con `..`, `/` o `\` se rechaza | Sí | | |
| 7 | Preparar tu espacio de trabajo | Cada equipo | Ejecutar *Preparar* | Se crean `C:\Laboratorio\<ID>` y `/srv/laboratorio/<ID>`, cada uno con `Archivos`, `Respaldos`, `Evidencias`, `Informes`, `Temporales`, `Restaurados`, `identificacion.txt` y `actividad.csv` | Repetir la acción no borra nada. La verificación posterior lista cada elemento | Sí | | |
| 8 | Información del equipo | Cada equipo | Abrir *Información* | Se muestran el sistema, la versión, la CPU y la RAM reales | Los datos coinciden con `systeminfo` o `uname -a` en el equipo | — | | |
| 9 | Uso del procesador | Cada equipo | Medir con un intervalo de 2 s | Se muestra el porcentaje medido en ese intervalo | Cambiar el intervalo modifica la duración de la medición | — | | |
| 10 | Uso de memoria | Cada equipo | Consultar | Se muestran el total, lo usado y lo disponible | Lo usado más lo disponible es aproximadamente igual al total | — | | |
| 11 | Espacio en disco | Cada equipo | Consultar | Se muestran la capacidad, lo usado y lo libre de cada unidad | Los valores coinciden con `df -h` o `Get-Volume` | — | | |
| 12 | Programas en ejecución | Cada equipo | Listar | Se muestran los procesos con PID, CPU y memoria | No existe ningún botón para terminar procesos de otros usuarios | — | | |
| 13 | Configuración de red | Cada equipo | Consultar | Se muestran la IP, la MAC, la puerta de enlace y el DNS de cada interfaz | La IP coincide con la tabla del laboratorio | — | | |
| 14 | Probar conectividad | Cada equipo | Ejecutar ping o la prueba TCP | Se muestran la respuesta y la latencia, o "sin respuesta" | Si el ping está bloqueado pero el puerto 22/5985 responde, el equipo **no** se marca como apagado | Sí | | |
| 15 | Comprobar un puerto | 22, 445, 5985, 18080 | Probar cada puerto | El resultado es *aceptada*, *rechazada* o *sin respuesta* | Un puerto cerrado aparece como rechazado y uno filtrado como sin respuesta | Sí | | |
| 16 | Ver servicios | BOSGAME-SRV, raspi | Listar | Se muestran los servicios con su estado | Aparecen `SemestralTCP` y `semestral-tcp.service` | — | | |
| 17 | Iniciar un servicio | Servicio de práctica | Iniciar | El estado final es "activo" y está **comprobado** | Noctis vuelve a consultar el estado hasta llegar a "activo", sin conformarse con el código de salida. Opcional: acción 15 sobre el puerto 18080 | Sí | | |
| 18 | Detener un servicio | Servicio de práctica | Detener | El estado final es "detenido" y está comprobado | Intentar detener WinRM, SMB o SSH queda **bloqueado** | Sí | | |
| 19 | Reiniciar un servicio | Servicio de práctica | Reiniciar | El servicio vuelve a estar "activo" y comprobado | La hora de inicio del servicio cambia | Sí | | |
| 20 | Explorar tus archivos | Cada equipo | Navegar por `Archivos` | Se listan las entradas con su tipo, tamaño y fecha | Intentar salir del espacio con `..` se rechaza | Sí | | |
| 21 | Crear una carpeta | Cada equipo | Crear `prueba` | La carpeta queda creada | Un nombre con `..` o `/` se rechaza y una carpeta existente no se sobrescribe | Sí | | |
| 22 | Enviar un archivo | Cada equipo | Subir un archivo de 50 MB y otro de 0 bytes | Se muestran el progreso, las velocidades actual y promedio, el tiempo transcurrido y la ETA | Los SHA-256 local y remoto son iguales; el archivo vacío muestra 100 % sin dividir entre cero | Sí | | |
| 23 | Descargar un archivo | Cada equipo | Descargar a `Recuperados\<ID>` | Igual que la acción 22 | Los SHA-256 coinciden; si no coinciden, la transferencia queda en "falla de integridad" | Sí | | |
| 24 | Copiar un archivo | Cada equipo | Copiar dentro de `Archivos` | Se crea la copia | Los SHA-256 del origen y la copia son iguales | Sí | | |
| 25 | Crear un respaldo | Cada equipo | Respaldar `Archivos` | Se crea el respaldo en `Respaldos` con su manifiesto de sumas | El respaldo no incluye `Respaldos` ni `Restaurados` | Sí | | |
| 26 | Restaurar un respaldo | Cada equipo | Restaurar en `Restaurados` | Los archivos quedan restaurados | Cada SHA-256 coincide con el manifiesto del respaldo | Sí | | |
| 27 | Analizar temporales | Cada equipo | Analizar `Temporales` | Se listan los archivos con su tamaño total | Los enlaces y *junctions* no se siguen | Sí | | |
| 28 | Limpiar temporales | Cada equipo | Borrar una selección | Solo se borra lo seleccionado y se informa el espacio liberado | Borrar una *junction* no borra su destino | Sí | | |
| 29 | Historial de actividad | — | Abrir *Historial* | Aparecen todas las operaciones, incluidas las fallidas | Sin conexión, el registro queda pendiente en local y se sincroniza después **sin duplicarse** | Sí | | |
| 30 | Generar un informe | — | Generar el informe individual | El informe se guarda en local y en `Informes` de cada equipo | El informe no contiene contraseñas | — | | |
| 31 | Recuperar desde otra carpeta | BOSGAME-SRV | Usar la ruta revelada el día del examen, local o UNC `\\192.168.10.223\EvaluacionSemestral\...` | El archivo se copia en `Recuperados\<ID>` | El SHA-256 coincide. Es la única ruta fuera del espacio asignado que se permite | Sí | | |

> La acción 32 (*Diagnóstico guiado*) no forma parte de las 31 acciones evaluadas y está oculta (`src/data/features.ts`).

## Pruebas negativas (seguridad)

| Caso | Esperado | Resultado |
|---|---|---|
| Buscar la contraseña en el inventario, en `actividad.csv`, en los informes y en los registros | No aparece | |
| Ruta `..\..\Windows` en el explorador o en una transferencia | Se rechaza | |
| Nombre de servicio con `;`, `&`, `|` o comillas | Se rechaza antes de ejecutar nada | |
| Detener `WinRM`, `LanmanServer` o `ssh` | Se bloquea con un mensaje | |
| Cancelar una transferencia a la mitad | Queda en estado "cancelada" sin archivo parcial dado por bueno | |
| Desconectar el cable durante una consulta | Aparece el error con "sin respuesta" tras el *timeout* configurado y la UI no se congela | |

## Pruebas automáticas

Desde `src-tauri/` se ejecuta `cargo test`. Las pruebas marcadas como `ignored` necesitan un servidor real y se ejecutan con `cargo test -- --ignored`.

| Cliente | Resultado | Observaciones |
|---|---|---|
| Windows 10 (x64) | 58 superadas, 8 ignoradas; `clippy` sin avisos | Usa el SFTP y el SSH locales, las operaciones SMB nativas con rechazo de *junctions*, el lanzador PSRP y el *worker* PowerShell |
| Linux (Debian 13, x64) | 56 superadas, 4 ignoradas; `clippy` sin avisos | Incluye el *worker* PSRP en Python (`pypsrp`) |
| Linux contra Samba 4.22 real | `python_worker_against_samba` superada | Rechazo de una clave errónea, archivo de 3 MB idéntico, archivo vacío, UTF-8, listado, "no encontrado", enlace hacia fuera del recurso bloqueado y limpieza completa |

**Lo que no se puede probar fuera del laboratorio:** la sesión WinRM y el acceso SMB contra BOSGAME-SRV con su cuenta restringida. Se comprueban con las acciones 4, 20–26 y 31 de esta matriz.
