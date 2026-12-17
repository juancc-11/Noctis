export type Platform = "windows" | "linux";
/** Protocolo de administración: SSH (órdenes + SFTP) o PSRP/WinRM (órdenes) + SMB (archivos). */
export type Protocolo = "ssh" | "winrm";

/** Equipo del inventario persistente. Nunca incluye contraseñas. */
export interface Device {
  id: string;
  nombre: string;
  direccion: string;
  sistema: Platform;
  descripcion: string;
  /** Puerto del protocolo de administración (22 SSH, 5985 WinRM). */
  puertoSsh: number;
  protocolo: Protocolo;
  /** Servicios de práctica que pueden iniciarse, detenerse o reiniciarse. */
  serviciosAutorizados: string[];
  /** Autorizado para la ruta revelada por el docente (acción 31). */
  recuperacionAutorizada: boolean;
  /** «Este equipo»: administrado mediante el puente local de Noctis (127.0.0.1). */
  local?: boolean;
}

export interface DeviceInput {
  id: string | null;
  nombre: string;
  direccion: string;
  sistema: Platform;
  descripcion: string;
  puertoSsh: number;
  protocolo: Protocolo;
  serviciosAutorizados: string[];
  recuperacionAutorizada: boolean;
}

/** Resultado de red de la última prueba (TCP), independiente de la autenticación. */
export type NetworkState = "disponible" | "rechazado" | "sin_respuesta" | "inalcanzable";
export type HostKeyState = "conocida" | "nueva_aceptada" | "desconocida" | "cambiada";

export interface StudentIdentity {
  id: string;
  nombreCompleto: string;
  grupo: string;
  sesion: string;
  registradoEn: string;
}

export interface ConnectionInfo {
  deviceId: string;
  usuario: string;
  conectadoDesde: string;
  hostnameRemoto: string;
  huella: string;
  /** «SSH» o «PSRP/WinRM». */
  protocolo: string;
  activa: boolean;
  operacionesEnCurso: number;
  carpetaLista: boolean;
  advertencias: string[];
}

export interface ConnectReport {
  red: NetworkState | null;
  huella: string | null;
  estadoHuella: HostKeyState | null;
  autenticado: boolean;
  hostnameRemoto: string | null;
  sistemaRemoto: string | null;
  destinoVerificado: boolean;
  instruccionVerificacion: string | null;
  advertencias: string[];
  conexion: ConnectionInfo | null;
}

export interface DisconnectReport {
  operacionesCanceladas: number;
  sesionCerrada: boolean;
}

export interface ItemStatus {
  estado: string;
  elemento: string;
  detalle: string | null;
}

export interface DeviceFolderResult {
  deviceId: string | null;
  equipo: string;
  ruta: string;
  estado: "completado" | "fallido" | "sin_sesion";
  elementos: ItemStatus[];
  verificacion: ItemStatus[];
  verificado: boolean;
  instrucciones: string[];
  error: string | null;
  tiempo: number;
}

export interface SyncReport {
  sincronizadas: number;
  pendientes: number;
  errores: string[];
}

export interface PrepareReport {
  local: DeviceFolderResult;
  equipos: DeviceFolderResult[];
  sincronizacion: SyncReport | null;
}

export type RegistroEstado = "remoto" | "pendiente" | "local";

export interface EvidenceRecord {
  operacion: string;
  sesion: string;
  estudiante: string;
  equipo: string;
  equipoId: string | null;
  fecha: string;
  accion: string;
  origen: string | null;
  destino: string | null;
  parametros: string;
  resultado: string;
  verificado: boolean;
  error: string | null;
  evidencia: string | null;
  registro: RegistroEstado;
}

export interface EvidenceOverview {
  historial: EvidenceRecord[];
  pendientes: string[];
  total: number;
}

export interface ClearHistoryReport {
  archivados: number;
  archivo: string | null;
  pendientesConservados: number;
}
