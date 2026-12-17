export type MonitorKind = "info" | "cpu" | "memoria" | "almacenamiento" | "procesos" | "resumen";

export interface DeviceInfo {
  nombre: string | null;
  sistema: string | null;
  version: string | null;
  arquitectura: string | null;
  procesador: string | null;
  modelo: string | null;
  nucleos: number | null;
  /** bytes */
  memoriaInstalada: number | null;
}

export interface CpuReading {
  porcentaje: number;
  intervaloMs: number;
  nucleos: number | null;
  carga: [number, number, number] | null;
  metodo: string;
}

export interface MemoryReading {
  total: number;
  disponible: number;
  usada: number;
  libre: number | null;
  swapTotal: number | null;
  swapUsada: number | null;
  fuente: string;
}

export interface Disk {
  ubicacion: string;
  dispositivo: string | null;
  etiqueta: string | null;
  tipo: string | null;
  total: number;
  usado: number;
  libre: number;
}

export interface ProcessEntry {
  pid: number;
  nombre: string;
  usuario: string | null;
  cpu: number | null;
  memoria: number | null;
}

export interface ProcessList {
  procesos: ProcessEntry[];
  intervaloMs: number;
  nucleos: number | null;
  nota: string;
}

export interface MonitorResponse {
  fecha: string;
  muestreoMs: number;
  info: DeviceInfo | null;
  cpu: CpuReading | null;
  memoria: MemoryReading | null;
  almacenamiento: Disk[] | null;
  procesos: ProcessList | null;
  instrucciones: string[];
  errores: string[];
}

/** Último valor de cada consulta con su fecha real de obtención. */
export interface Timed<T> {
  valor: T;
  fecha: string;
}

export interface DeviceMetrics {
  info?: Timed<DeviceInfo>;
  cpu?: Timed<CpuReading>;
  memoria?: Timed<MemoryReading>;
  almacenamiento?: Timed<Disk[]>;
  procesos?: Timed<ProcessList>;
  /** Historial de muestras reales de CPU (máx. 60). */
  cpuHistorial: { fecha: string; valor: number }[];
  instrucciones: string[];
}
