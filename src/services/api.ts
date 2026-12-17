// Comandos tipados del backend en Rust. Cada uno devuelve el contrato OperationResult.
import { invokeNoctis } from "./noctisClient";
import type { OperationResult } from "../types/operation";
import type {
  ClearHistoryReport,
  ConnectionInfo,
  ConnectReport,
  Device,
  DeviceInput,
  DisconnectReport,
  EvidenceOverview,
  PrepareReport,
  StudentIdentity,
  SyncReport,
} from "../types/inventory";
import type { Preferences, PreferencesInput } from "../types/init";
import type { CleanReport, PendingReport, ReportResult, ReportSync, TempAnalysis } from "../types/maintenance";
import type { BackupInfo, BackupReport, CopyReport, CreateFolderReport, FolderListing, RestoreReport, TransferReport } from "../types/files";
import type { MonitorKind, MonitorResponse } from "../types/monitoring";
import type {
  ConnectivityMethod,
  ConnectivityReport,
  NetworkResponse,
  PortReport,
  QuickDiagReport,
  ServiceAction,
  ServiceActionReport,
  ServicesResponse,
} from "../types/network";

import type { ClosureReport, DiagCase, DiagOption, DiagPreview, DiagStep, EvidenceFile, RestoreCheck } from "../types/diag32";

export interface SessionSnapshot {
  estudiante: StudentIdentity | null;
  conexiones: ConnectionInfo[];
  equipos: Device[];
  preferencias: Preferences;
}

export const api = {
  getSession: () => invokeNoctis<SessionSnapshot>("get_session"),
  listConnections: () => invokeNoctis<ConnectionInfo[]>("list_connections"),

  saveDevice: (input: DeviceInput) => invokeNoctis<OperationResult<Device[]>>("save_device", { input }),
  deleteDevice: (id: string) => invokeNoctis<OperationResult<Device[]>>("delete_device", { id }),
  savePreferences: (input: PreferencesInput) => invokeNoctis<OperationResult<Preferences>>("save_preferences", { input }),

  registerStudent: (input: { nombreCompleto: string; grupo: string; id: string }) =>
    invokeNoctis<OperationResult<StudentIdentity>>("register_student", { input }),

  /** La contraseña viaja solo en esta llamada; Rust la guarda en memoria y la borra al desconectar. */
  connectDevice: (deviceId: string, usuario: string, contrasena: string, aceptarHuella: string | null) =>
    invokeNoctis<OperationResult<ConnectReport>>("connect_device", { deviceId, usuario, contrasena, aceptarHuella }),
  connectLocal: () => invokeNoctis<OperationResult<ConnectReport>>("connect_local"),
  disconnectDevice: (deviceId: string) => invokeNoctis<OperationResult<DisconnectReport>>("disconnect_device", { deviceId }),
  exitApp: () => invokeNoctis<void>("exit_app"),
  forgetHostKey: (deviceId: string) => invokeNoctis<OperationResult<boolean>>("forget_host_key", { deviceId }),

  prepareStudentFolders: () => invokeNoctis<OperationResult<PrepareReport>>("prepare_student_folders"),

  /** `registrar=false` para actualizaciones automáticas (los fallos se registran siempre). */
  queryMonitor: (deviceId: string, tipo: MonitorKind, opId: string, muestreoMs: number, registrar: boolean) =>
    invokeNoctis<OperationResult<MonitorResponse>>("query_monitor", { deviceId, tipo, opId, muestreoMs, registrar }),
  cancelOperation: (opId: string) => invokeNoctis<boolean>("cancel_operation", { opId }),

  queryNetwork: (deviceId: string, opId: string) => invokeNoctis<OperationResult<NetworkResponse>>("query_network", { deviceId, opId }),
  /** `destino`: id de un equipo del inventario o una dirección de la LAN. */
  testConnectivity: (destino: string, metodo: ConnectivityMethod, puerto: number | null, intentos: number, timeoutMs: number, opId: string) =>
    invokeNoctis<OperationResult<ConnectivityReport>>("test_connectivity", { destino, metodo, puerto, intentos, timeoutMs, opId }),
  checkPort: (destino: string, puerto: number, timeoutMs: number) =>
    invokeNoctis<OperationResult<PortReport>>("check_port", { destino, puerto, timeoutMs }),
  listServices: (deviceId: string, opId: string) => invokeNoctis<OperationResult<ServicesResponse>>("list_services", { deviceId, opId }),
  controlService: (deviceId: string, nombre: string, accion: ServiceAction, opId: string) =>
    invokeNoctis<OperationResult<ServiceActionReport>>("control_service", { deviceId, nombre, accion, confirmado: true, opId }),

  quickDiagnosis: (opId: string) => invokeNoctis<OperationResult<QuickDiagReport>>("quick_diagnosis", { opId }),

  // Archivos y recuperación (acciones 20 a 26 y 31). `ruta` es relativa a la carpeta del estudiante.
  listFolder: (deviceId: string, ruta: string) => invokeNoctis<OperationResult<FolderListing>>("list_folder", { deviceId, ruta }),
  createFolder: (deviceId: string, ruta: string, nombre: string) =>
    invokeNoctis<OperationResult<CreateFolderReport>>("create_folder", { deviceId, ruta, nombre }),
  uploadFile: (deviceId: string, opId: string, origenLocal: string, rutaDestino: string, sobrescribir: boolean) =>
    invokeNoctis<OperationResult<TransferReport>>("upload_file", { deviceId, opId, origenLocal, rutaDestino, sobrescribir }),
  downloadFile: (deviceId: string, opId: string, rutaArchivo: string, sobrescribir: boolean) =>
    invokeNoctis<OperationResult<TransferReport>>("download_file", { deviceId, opId, rutaArchivo, sobrescribir }),
  copyFile: (deviceId: string, rutaOrigen: string, rutaDestino: string, nombre: string) =>
    invokeNoctis<OperationResult<CopyReport>>("copy_file", { deviceId, rutaOrigen, rutaDestino, nombre }),
  listBackups: (deviceId: string) => invokeNoctis<OperationResult<BackupInfo[]>>("list_backups", { deviceId }),
  createBackup: (deviceId: string, rutaCarpeta: string) => invokeNoctis<OperationResult<BackupReport>>("create_backup", { deviceId, rutaCarpeta }),
  restoreBackup: (deviceId: string, nombre: string) => invokeNoctis<OperationResult<RestoreReport>>("restore_backup", { deviceId, nombre }),
  listRevealed: (deviceId: string, ruta: string) => invokeNoctis<OperationResult<FolderListing>>("list_revealed", { deviceId, ruta }),
  recoverFile: (deviceId: string, opId: string, ruta: string, archivo: string, sobrescribir: boolean) =>
    invokeNoctis<OperationResult<TransferReport>>("recover_file", { deviceId, opId, ruta, archivo, sobrescribir }),

  analyzeTemp: (deviceId: string) => invokeNoctis<OperationResult<TempAnalysis>>("analyze_temp", { deviceId }),
  cleanTemp: (deviceId: string, rutas: string[]) => invokeNoctis<OperationResult<CleanReport>>("clean_temp", { deviceId, rutas, confirmado: true }),
  generateReport: () => invokeNoctis<OperationResult<ReportResult>>("generate_report"),
  syncPendingReports: () => invokeNoctis<OperationResult<ReportSync>>("sync_pending_reports"),
  listPendingReports: () => invokeNoctis<PendingReport[]>("list_pending_reports"),

  diagStart: (deviceId: string, desde: number, hasta: number, opId: string) =>
    invokeNoctis<OperationResult<DiagCase>>("diag_start", { deviceId, desde, hasta, opId }),
  diagGet: () => invokeNoctis<DiagCase | null>("diag_get"),
  diagReset: () => invokeNoctis<void>("diag_reset"),
  diagPreview: (opcion: DiagOption) => invokeNoctis<OperationResult<DiagPreview>>("diag_preview", { opcion }),
  diagRun: (opcion: DiagOption, justificacion: string | null, opId: string) =>
    invokeNoctis<OperationResult<DiagStep>>("diag_run", { opcion, justificacion, confirmado: true, opId }),
  diagVerifyClosure: (puerto: number, opId: string) => invokeNoctis<OperationResult<ClosureReport>>("diag_verify_closure", { puerto, opId }),
  diagSaveEvidence: () => invokeNoctis<OperationResult<EvidenceFile>>("diag_save_evidence"),
  diagVerifyRestore: (servicio: string, puerto: number, opId: string) =>
    invokeNoctis<OperationResult<RestoreCheck>>("diag_verify_restore", { servicio, puerto, opId }),
  getEvidence: (limit = 200) => invokeNoctis<OperationResult<EvidenceOverview>>("get_evidence", { limit }),
  clearHistory: () => invokeNoctis<OperationResult<ClearHistoryReport>>("clear_history", { confirmado: true }),
  syncPendingEvidence: () => invokeNoctis<OperationResult<SyncReport>>("sync_pending_evidence"),
};

/** Texto de error de una llamada fallida (excepción de IPC u OperationResult fallido). */
export function errorText(caught: unknown): string {
  return caught instanceof Error ? caught.message : String(caught);
}
