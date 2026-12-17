# Noctis — Ficha del producto

| | |
|---|---|
| **Nombre** | Noctis |
| **Versión** | 0.1.0 |
| **Autor** | Juan Chen |
| **Propósito** | Diagnóstico, monitoreo y administración remota de equipos Windows y Linux en red local, sin internet |
| **Plataformas del cliente** | Windows 10/11 x64 (instaladores NSIS y MSI) y Linux x64 (paquetes `.deb` y AppImage) |
| **Equipos administrados** | BOSGAME-SRV (Windows 11) y raspi01, raspi02 y raspi03 (Debian 13, Raspberry Pi 5) |
| **Protocolos** | SSH/SFTP (22) con las Raspberry. WinRM/PSRP (5985, cifrado por Negotiate/NTLM) y SMB (445) con BOSGAME |
| **Interfaz** | 8 secciones y 31 acciones. Estética *Luminous Glassmorphism* con la paleta oficial de 6 colores |

## Funciones
1. **Panel principal:** inventario, disponibilidad de red, sesión, recursos y alertas.
2. **Equipos y conexiones:** inventario sin contraseñas, autenticación, perfil del estudiante y carpeta de trabajo.
3. **Monitoreo:** CPU, RAM, discos y procesos reales, con intervalo y *timeout* configurables y cancelación.
4. **Red y diagnóstico:** interfaces, ICMP/TCP y puertos con tres estados (aceptada, rechazada o sin respuesta).
5. **Administración remota:** servicios de práctica con la instrucción visible y verificación real del estado.
6. **Archivos y recuperación:** exploración, transferencias medidas y verificadas por SHA-256, respaldo, restauración y ruta revelada.
7. **Mantenimiento:** análisis y limpieza selectiva de `Temporales`.
8. **Historial e informes:** evidencias con cola pendiente sin duplicados e informe individual.

## Garantías
- Las credenciales solo existen en memoria y se borran con `zeroize`.
- No hay métricas simuladas ni botones sin función.
- Las rutas se validan contra *path traversal*, enlaces y *junctions*. La única excepción controlada es la ruta revelada de BOSGAME.
- Las transferencias se miden de verdad y se verifican por suma de comprobación.
- Los servicios de acceso (WinRM, SMB, SSH) están protegidos.
- Se aplica una CSP estricta y no se carga nada externo.

## Requisitos
- **Windows:** WebView2, que ya viene incluido en Windows 11 y que el instalador gestiona si falta. Para WinRM, BOSGAME-SRV debe estar en TrustedHosts.
- **Linux:** WebKitGTK 4.1. Para BOSGAME hace falta Python 3 con `pypsrp` y `smbprotocol` en `~/lab-linux`.
