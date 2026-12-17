import type { Device } from "./inventory";

export const INIT_EVENT = "app://init-progress";

export type PhaseState = "en_curso" | "completada" | "advertencia" | "fallida";

/** Payload del evento `app://init-progress` emitido por Rust. */
export interface InitProgress {
  fase: number;
  total: number;
  etiqueta: string;
  estado: PhaseState;
  detalle: string | null;
  percent: number;
}

export interface LastStudent {
  id: string;
  nombreCompleto: string;
  grupo: string;
}

export interface Preferences {
  carpetaLocal: string | null;
  timeoutConexionMs: number;
  timeoutOperacionMs: number;
  intervaloMonitoreoMs: number;
  rutaBaseWindows: string;
  rutaBaseLinux: string;
  usuarioPredeterminado: string;
  ultimoEstudiante: LastStudent | null;
}

export type PreferencesInput = Omit<Preferences, "ultimoEstudiante">;

export interface InitSummary {
  carpetaDatos: string;
  equipos: Device[];
  inventarioValido: boolean;
  preferencias: Preferences;
  carpetaLocalDisponible: boolean | null;
  advertencias: string[];
}
