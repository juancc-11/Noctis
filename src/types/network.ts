export interface IpEntry {
  ip: string;
  prefijo: number | null;
}

export interface NetInterface {
  nombre: string;
  descripcion: string | null;
  estado: string | null;
  tipo: string | null;
  mac: string | null;
  ipv4: IpEntry[];
  ipv6: IpEntry[];
  puertas: string[];
  dns: string[];
}

export interface NetworkResponse {
  fecha: string;
  config: { interfaces: NetInterface[]; dnsGlobal: string[] };
  instrucciones: string[];
}

export type ConnectivityMethod = "icmp" | "tcp";

export interface Attempt {
  numero: number;
  respondio: boolean;
  tiempoMs: number | null;
  detalle: string | null;
}

export interface ConnectivityReport {
  destino: string;
  ip: string;
  origen: string;
  metodo: ConnectivityMethod;
  descripcionMetodo: string;
  puerto: number | null;
  intentos: Attempt[];
  enviados: number;
  recibidos: number;
  perdidaPct: number;
  minimoMs: number | null;
  promedioMs: number | null;
  maximoMs: number | null;
  estado: "responde" | "parcial" | "sin_respuesta";
  interpretacion: string;
  cancelada: boolean;
  fecha: string;
}

export type PortState = "aceptada" | "rechazada" | "sin_respuesta" | "inalcanzable";

export interface PortReport {
  destino: string;
  ip: string;
  puerto: number;
  estado: PortState;
  tiempoMs: number | null;
  esperaMs: number;
  interpretacion: string;
  fecha: string;
}

export type ServiceState = "activo" | "detenido" | "fallido" | "iniciando" | "deteniendo" | "pausado" | "no_existe" | "desconocido";

export interface ServiceInfo {
  nombre: string;
  descripcion: string | null;
  estado: ServiceState;
  estadoOriginal: string;
  inicio: string | null;
  pid: number | null;
  memoria: number | null;
}

export interface ServicesResponse {
  fecha: string;
  servicios: ServiceInfo[];
  autorizados: string[];
  instrucciones: string[];
}

export type ServiceAction = "iniciar" | "detener" | "reiniciar";

export interface ServiceActionReport {
  servicio: string;
  accion: ServiceAction;
  antes: ServiceInfo | null;
  despues: ServiceInfo | null;
  esperado: ServiceState;
  codigoSalida: number | null;
  salida: string;
  transiciones: { ms: number; estado: ServiceState; original: string }[];
  verificado: boolean;
  advertencias: string[];
  instrucciones: string[];
}

export const SCAN_EVENT = "diag://scan-step";

export interface ScanResult {
  deviceId: string;
  equipo: string;
  ip: string | null;
  puerto: number;
  red: import("./inventory").NetworkState;
  tiempoMs: number | null;
  detalle: string | null;
}

export interface ScanStep {
  completados: number;
  total: number;
  percent: number;
  resultado: ScanResult;
}

export interface QuickDiagReport {
  resultados: ScanResult[];
  cancelado: boolean;
  fecha: string;
}
