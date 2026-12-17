export type PendingKind = "evidencia" | "informe";

export interface PendingRecord {
  id: string;
  kind: PendingKind;
  createdAt: string;
  operationName: string;
  retryCount: number;
}
