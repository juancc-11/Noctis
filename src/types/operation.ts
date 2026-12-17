export type OperationStatus = "pendiente" | "ejecutando" | "completado" | "fallido" | "cancelado";

export interface OperationResult<T = unknown> {
  destino: string;
  estado: OperationStatus;
  resultado: T | null;
  error: string | null;
  tiempo: number;
}
