# Noctis — Manual de usuario

Noctis es una herramienta de escritorio para diagnosticar, monitorear y administrar los equipos del laboratorio por la red local. Funciona sin internet.

> **Capturas:** cada `[Captura N]` marca dónde va una imagen de `docs/capturas/`. Antes de tomar las capturas, oculta o difumina cualquier contraseña. Noctis nunca la muestra, pero el campo de texto sí la contiene mientras escribes.

---

## 1. Instalación

### Windows 10/11

1. Ejecuta `Noctis_0.1.0_x64-setup.exe`, o el `.msi` si lo instalas con políticas de grupo.
2. Abre Noctis desde el menú Inicio.
3. **Solo para BOSGAME (WinRM):** Windows únicamente se conecta por WinRM sobre HTTP a equipos de confianza. Si al conectar aparece el aviso *TrustedHosts*, abre PowerShell **como administrador** y ejecuta el comando que muestra Noctis:
   ```powershell
   Set-Item WSMan:\localhost\Client\TrustedHosts -Value "192.168.10.223" -Concatenate -Force
   ```

### Linux (Debian/Ubuntu)

1. Instala el paquete:
   ```bash
   sudo apt install ./noctis_0.1.0_amd64.deb
   ```
   También puedes ejecutar `Noctis_0.1.0_amd64.AppImage` directamente.
2. **Solo para BOSGAME (WinRM y SMB):** prepara el entorno Python que usa Noctis:
   ```bash
   python3 -m venv ~/lab-linux
   ~/lab-linux/bin/pip install pypsrp smbprotocol
   ```
   Noctis busca el intérprete en este orden:
   1. La variable `NOCTIS_PYTHON`.
   2. `~/lab-linux/bin/python3`.
   3. `python3`.

---

## 2. Primeros pasos

`[Captura 1: pantalla principal con la barra superior]`

La **barra superior** siempre muestra:
- Tu identidad.
- El equipo seleccionado.
- Su IP.
- El usuario de la sesión.
- El estado de la conexión.

Comprueba estos datos antes de cada operación.

1. **Perfil (acción 6):** en *Equipos y conexiones*, escribe tu nombre, tu grupo y tu `<ID>`.
2. **Registrar equipos (acción 3):**

   | Equipo | IP | Sistema | Conexión | Puerto |
   |---|---|---|---|---|
   | BOSGAME-SRV | 192.168.10.223 | Windows | WinRM | 5985 |
   | raspi01 | 192.168.10.224 | Linux | SSH | 22 |
   | raspi02 | 192.168.10.225 | Linux | SSH | 22 |
   | raspi03 | 192.168.10.226 | Linux | SSH | 22 |

   `[Captura 2: formulario de equipo]`
3. **Conectar (acción 4):** elige el equipo, escribe el usuario y la contraseña, y pulsa *Conectar*.
   - En BOSGAME el usuario puede escribirse como `EQUIPO\usuario`.
   - La contraseña solo se guarda en memoria mientras dura la sesión y desaparece al desconectar o al cerrar Noctis.
   - La primera vez que te conectas a una Raspberry, Noctis te muestra su huella SSH para que la confirmes.

   `[Captura 3: conexión establecida]`
4. **Preparar el espacio (acción 7):** crea tu carpeta `C:\Laboratorio\<ID>` o `/srv/laboratorio/<ID>` con estas subcarpetas y archivos:
   - `Archivos`
   - `Respaldos`
   - `Evidencias`
   - `Informes`
   - `Temporales`
   - `Restaurados`
   - `identificacion.txt`
   - `actividad.csv`

   La acción nunca borra nada que ya exista.

---

## 3. Secciones

### 3.1 Panel principal (acciones 1–2)
Cada equipo muestra tres estados independientes, siempre con texto y color:
- **Inventario:** el equipo está registrado.
- **Red:** el equipo responde por ping o en su puerto.
- **Sesión:** hay una sesión autenticada.

Un equipo que no responde al ping **no** se considera apagado si su puerto responde.

`[Captura 4]`

### 3.2 Equipos y conexiones (acciones 3–8)
Desde aquí registras equipos, te conectas y desconectas, creas tu perfil, preparas tu carpeta y ves la información del sistema.

### 3.3 Monitoreo (acciones 9–12)
CPU, memoria, discos y procesos, todos medidos en el equipo real.
- Puedes ajustar el intervalo y el *timeout* de cada consulta.
- Cualquier consulta puede cancelarse.

`[Captura 5]`

### 3.4 Red y diagnóstico (acciones 13–15)
- Interfaces de red.
- Prueba de conectividad.
- Prueba de puertos.

El resultado de un puerto es uno de estos tres:
- **Aceptada:** hay un servicio escuchando.
- **Rechazada:** el puerto está cerrado.
- **Sin respuesta:** el puerto está filtrado o el equipo no responde.

`[Captura 6: prueba de 22, 445, 5985 y 18080]`

### 3.5 Administración remota (acciones 16–19)
Lista los servicios y permite iniciar, detener o reiniciar los de práctica: `SemestralTCP` en BOSGAME y `semestral-tcp.service` en las Raspberry.
- Antes de ejecutar, Noctis muestra **la instrucción exacta**.
- Después muestra la salida y vuelve a consultar el estado hasta confirmar el resultado.
- Los servicios de acceso (WinRM, SMB, SSH, red) están protegidos: Noctis no permite detenerlos.
- En Linux el permiso se intenta en este orden:
  1. polkit.
  2. `sudo -n`.
  3. `sudo` con tu contraseña de sesión, enviada por la entrada estándar y nunca por la línea de órdenes.

`[Captura 7: instrucción mostrada y resultado verificado]`

### 3.6 Archivos y recuperación (acciones 20–26 y 31)
- **Explorar y crear carpetas** dentro de tu espacio. Las rutas con `..`, los enlaces y las *junctions* se rechazan.
- **Enviar, descargar y copiar:** se muestran el archivo, el destino, los bytes, el porcentaje, las velocidades actual y promedio (MB/s), el tiempo transcurrido y la ETA. Una transferencia solo se marca como **completada** cuando los SHA-256 de origen y destino coinciden.
- **Respaldar y restaurar:** el respaldo queda en `Respaldos` y la restauración en `Restaurados`. Cada archivo restaurado se compara con las sumas del respaldo.
- **Ruta revelada (acción 31, solo BOSGAME):** escribe la ruta que se entrega el día de la evaluación. Puede ser local (`C:\...`) o UNC (`\\192.168.10.223\EvaluacionSemestral\...`). El archivo se recupera en `<carpeta local>\<ID>\Recuperados` de tu computador.
- En BOSGAME, los archivos viajan por **SMB (445)** y las órdenes por **WinRM (5985)**. En las Raspberry ambos van por **SSH/SFTP (22)**.

`[Captura 8: transferencia con progreso y verificación]`

### 3.7 Mantenimiento (acciones 27–28)
Analiza `Temporales` y borra solo lo que marques. Al terminar, informa el espacio liberado. No sigue enlaces ni *junctions*.

### 3.8 Historial e informes (acciones 29–30)
- Cada operación queda registrada, también las fallidas, separando la ejecución de la verificación.
- Si el equipo no está disponible, el registro queda **pendiente** en local y se sincroniza después sin duplicarse.
- El informe individual se guarda en local y en `Informes` de cada equipo.

`[Captura 9]`

---

### 3.9 Salir de Noctis
El botón **Salir de Noctis**, al pie del menú lateral, y la **X** de la ventana piden la misma confirmación (Cancelar o Salir). El aviso indica cuántas sesiones están abiertas y cuántas transferencias se cancelarán.

Al confirmar, Noctis:
- Cancela las operaciones en curso.
- Cierra cada sesión y lo registra en el historial (acción 5).
- Borra las contraseñas de la memoria.
- Se cierra.

## 4. Mensajes frecuentes

| Mensaje | Causa | Qué hacer |
|---|---|---|
| Credenciales rechazadas | El usuario o la contraseña no son correctos | Revisa el usuario. En BOSGAME prueba con `BOSGAME-SRV\usuario` |
| TrustedHosts | Es un cliente Windows y el equipo no es de confianza | Ejecuta el comando que muestra Noctis (§1) |
| Sin respuesta | Un firewall, un cable o un equipo apagado | Prueba el puerto con la acción 15 |
| Conexión rechazada | El servicio no está escuchando | Comprueba el servicio en el equipo |
| Error 1219 (SMB) | Windows ya tiene otra conexión a ese equipo con otro usuario | Ejecuta `net use \\192.168.10.223 /delete` |
| Falta Python o pypsrp | Es un cliente Linux sin el entorno instalado | Sigue el §1, apartado Linux |
| Huella SSH distinta | El equipo cambió de clave o alguien suplanta su IP | No continúes y avisa al responsable |

## 5. Seguridad

- Las contraseñas solo existen en memoria durante la sesión. No se guardan en el inventario, en los registros, en los informes ni en el código.
- Las órdenes remotas se construyen con plantillas fijas y argumentos validados; nunca se concatena texto libre.
- La aplicación no carga recursos de internet. Su política de seguridad (CSP) solo permite contenido propio.
