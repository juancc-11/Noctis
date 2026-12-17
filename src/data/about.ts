/** Datos de la ficha "Acerca de". */
export const ABOUT = {
  nombre: "Noctis",
  version: "0.1.0",
  autor: "Juan Chen",
  proposito:
    "Diagnóstico, monitoreo y administración remota de equipos Windows y Linux en tu red local, sin depender de internet.",
  significado:
    "Noctis (del latín, «de la noche»): vigilancia técnica silenciosa sobre los equipos de la red local. El escarabajo rinoceronte dorado simboliza resistencia y protección.",
  compatibilidad: [
    "Cliente Windows 10/11 (x64): instaladores NSIS y MSI.",
    "Cliente Linux (x64): paquetes .deb y AppImage (WebKitGTK 4.1); para BOSGAME requiere Python 3 con pypsrp y smbprotocol en ~/lab-linux.",
    "Equipos Windows: PSRP/WinRM (5985, Negotiate/NTLM cifrado) para órdenes y SMB (445) para archivos.",
    "Equipos Linux: SSH y SFTP (22) con systemd. Este computador también, sin instalar nada.",
  ],
  creditos: [
    "Tauri 2 (MIT / Apache-2.0) · React 18 (MIT) · Vite (MIT)",
    "russh y russh-sftp — SSH/SFTP (Apache-2.0) · tokio (MIT) · serde (MIT / Apache-2.0) · sha2 (MIT / Apache-2.0)",
    "pypsrp (MIT) y smbprotocol (MIT) — PSRP y SMB desde el cliente Linux",
    "Iconos Lucide (ISC) · Fuentes del sistema (sin descargas)",
    "Logo, animaciones y cursores: diseño propio del proyecto Noctis",
  ],
};
