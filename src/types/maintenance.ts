export interface TempEntry {
  ruta: string;
  nombre: string;
  tipo: "archivo" | "carpeta" | "enlace" | "otro";
  bytes: number;
  modificado: string | null;
  nivel: number;
}

export interface TempAnalysis {
  carpeta: string;
  entradas: TempEntry[];
  totalBytes: number;
  archivos: number;
  carpetas: number;
  enlaces: number;
  truncado: boolean;
  fecha: string;
}

export interface CleanItem {
  ruta: string;
  estado: "eliminado" | "fallido" | "no_existe" | "omitido";
  bytes: number;
  error: string | null;
}

export interface CleanReport {
  carpeta: string;
  antesBytes: number;
  despuesBytes: number;
  antesArchivos: number;
  despuesArchivos: number;
  liberadoBytes: number;
  resultados: CleanItem[];
  fallidos: number;
}

export interface RemoteCopy {
  deviceId: string;
  equipo: string;
  estado: "verificada" | "fallida" | "pendiente";
  ruta: string | null;
  sha256: string | null;
  detalle: string | null;
}

export interface ReportResult {
  nombre: string;
  archivoLocal: string;
  sha256: string;
  bytes: number;
  registros: number;
  copias: RemoteCopy[];
  fecha: string;
}

export interface PendingReport {
  deviceId: string;
  equipo: string;
  estudiante: string;
  nombre: string;
  archivoLocal: string;
  motivo: string;
}

export interface ReportSync {
  copiadas: number;
  pendientes: PendingReport[];
  errores: string[];
}
