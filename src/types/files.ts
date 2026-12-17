export const PROGRESS_EVENT = "transfer://chunk-progress";

export type TransferState = "conectando" | "transfiriendo" | "verificando" | "completado" | "cancelado" | "error";

/** Payload de `transfer://chunk-progress` (bytes por segundo; la interfaz rotula MiB/s). */
export interface TransferProgress {
  id: string;
  archivo: string;
  equipo: string;
  origen: string;
  destino: string;
  totalBytes: number;
  bytes: number;
  percent: number;
  velocidadActualBps: number | null;
  velocidadPromedioBps: number | null;
  transcurridoMs: number;
  etaMs: number | null;
  estado: TransferState;
}

export type Integrity = "verificada" | "no_coincide" | "no_verificada";

export interface TransferReport {
  id: string;
  archivo: string;
  equipo: string;
  origen: string;
  destino: string;
  totalBytes: number;
  bytes: number;
  estado: TransferState;
  conflicto: boolean;
  sha256Origen: string | null;
  sha256Destino: string | null;
  integridad: Integrity;
  tiempoConexionMs: number;
  tiempoTransferenciaMs: number;
  tiempoVerificacionMs: number;
  velocidadPromedioBps: number | null;
  instrucciones: string[];
}

export interface FolderEntry {
  nombre: string;
  tipo: "carpeta" | "archivo" | "enlace" | "otro";
  bytes: number | null;
  modificado: string | null;
}

export interface FolderListing {
  ruta: string;
  rutaAbsoluta: string;
  entradas: FolderEntry[];
  totalBytes: number;
}

export interface CreateFolderReport {
  rutaAbsoluta: string;
  existia: boolean;
  verificado: boolean;
}

export interface CopyReport {
  origen: string;
  destino: string;
  conflicto: boolean;
  sugerencia: string | null;
  sha256Origen: string | null;
  sha256Copia: string | null;
  originalConservado: boolean;
  verificado: boolean;
  instrucciones: string[];
}

export interface ManifestEntry {
  ruta: string;
  bytes: number;
  sha256: string;
}

export interface BackupInfo {
  nombre: string;
  paquete: string;
  bytes: number;
  fecha: string | null;
  manifiesto: boolean;
}

export interface BackupReport {
  nombre: string;
  origen: string;
  paquete: string;
  manifiesto: string;
  archivos: ManifestEntry[];
  totalBytes: number;
  paqueteBytes: number;
  paqueteSha256: string | null;
  fecha: string;
  instrucciones: string[];
}

export interface FileComparison {
  ruta: string;
  estado: "coincide" | "diferente" | "falta" | "adicional";
  esperado: string | null;
  obtenido: string | null;
}

export interface RestoreReport {
  respaldo: string;
  destino: string;
  comparacion: FileComparison[];
  coinciden: number;
  esperados: number;
  verificado: boolean;
  instrucciones: string[];
}
