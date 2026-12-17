// Acción 32: diagnóstico y restauración guiada (tipos espejo de `diag32_cmd.rs`).
import type { PortState, ServiceActionReport } from "./network";

export const PORT_SCAN_EVENT = "diag://port-scan";

export interface PortCheck {
  puerto: number;
  estado: PortState;
  tiempoMs: number | null;
}

export interface Listener {
  direccion: string;
  puerto: number;
  pid: number | null;
  proceso: string | null;
  enRango: boolean;
  administrativo: boolean;
}

export interface DiagStep {
  numero: number;
  opcion: number;
  titulo: string;
  parametros: string;
  justificacion: string | null;
  instrucciones: string[];
  codigoSalida: number | null;
  salida: string;
  oyentes: Listener[] | null;
  servicio: ServiceActionReport | null;
  unidad: string | null;
  hallazgos: string[];
  verificado: boolean;
  error: string | null;
  fecha: string;
  tiempoMs: number;
}

export interface ClosureCheck {
  sonda: PortState;
  oyentes: Listener[];
}

export type ClosureState = "cerrado" | "abierto" | "reaparecio" | "indeterminado";

export interface ClosureReport {
  puerto: number;
  estado: ClosureState;
  primera: ClosureCheck;
  segunda: ClosureCheck | null;
  interpretacion: string;
  instrucciones: string[];
  reexploracionAbiertos: number[];
  reexploracionTotal: number;
  fecha: string;
}

export interface EvidenceFile {
  nombre: string;
  local: string | null;
  remota: string | null;
  sha256: string;
  estado: "verificada" | "pendiente";
  detalle: string | null;
  fecha: string;
}

export interface Check {
  nombre: string;
  correcto: boolean;
  detalle: string;
}

export interface RestoreCheck {
  servicio: string;
  puerto: number;
  comprobaciones: Check[];
  listo: boolean;
  mensaje: string;
  fecha: string;
}

export interface DiagCase {
  id: string;
  deviceId: string;
  equipo: string;
  sistema: "windows" | "linux";
  ip: string;
  estudiante: string;
  sesion: string;
  desde: number;
  hasta: number;
  puertoAdministrativo: number;
  inicio: string;
  exploracionInicial: PortCheck[];
  exploracionCancelada: boolean;
  pasos: DiagStep[];
  serviciosObservados: string[];
  cierre: ClosureReport | null;
  evidencia: EvidenceFile | null;
  restauracion: RestoreCheck | null;
}

export type DiagOption =
  | { opcion: "puertos" }
  | { opcion: "proceso_pid"; pid: number }
  | { opcion: "servicio_nombre"; nombre: string }
  | { opcion: "detener_servicio"; nombre: string }
  | { opcion: "terminar_proceso"; pid: number }
  | { opcion: "restaurar_servicio"; nombre: string };

export interface DiagPreview {
  opcion: number;
  titulo: string;
  instrucciones: string[];
  requiereJustificacion: boolean;
}

export interface PortScanStep {
  completados: number;
  total: number;
  percent: number;
  abiertos: number[];
}
