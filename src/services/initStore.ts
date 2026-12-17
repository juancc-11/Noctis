// Almacén de la inicialización, fuera de React: así el comando se ejecuta una sola vez
// aunque React.StrictMode monte el splash dos veces en desarrollo.
import { invokeNoctis, listenNoctis } from "./noctisClient";
import { INIT_EVENT, type InitProgress, type InitSummary } from "../types/init";
import type { OperationResult } from "../types/operation";

export interface InitSnapshot {
  phases: InitProgress[];
  current: InitProgress | null;
  result: OperationResult<InitSummary> | null;
  failure: string | null;
}

const EMPTY: InitSnapshot = { phases: [], current: null, result: null, failure: null };
let snapshot: InitSnapshot = EMPTY;
let running = false;
const subscribers = new Set<() => void>();

function update(patch: Partial<InitSnapshot>) {
  snapshot = { ...snapshot, ...patch };
  subscribers.forEach((notify) => notify());
}

export function subscribeInit(notify: () => void): () => void {
  subscribers.add(notify);
  return () => {
    subscribers.delete(notify);
  };
}

export function getInitSnapshot(): InitSnapshot {
  return snapshot;
}

export async function startInitialization(): Promise<void> {
  if (running || snapshot.result) return;
  running = true;
  update(EMPTY);
  const unlisten = await listenNoctis<InitProgress>(INIT_EVENT, ({ payload }) => {
    const phases = [...snapshot.phases.filter((p) => p.fase !== payload.fase), payload].sort((a, b) => a.fase - b.fase);
    update({ phases, current: payload });
  });
  try {
    const result = await invokeNoctis<OperationResult<InitSummary>>("initialize_app");
    update({ result, failure: result.estado === "completado" ? null : result.error ?? "La inicialización falló." });
  } catch (caught) {
    update({ failure: caught instanceof Error ? caught.message : String(caught) });
  } finally {
    unlisten();
    running = false;
  }
}

export function retryInitialization(): Promise<void> {
  snapshot = EMPTY;
  return startInitialization();
}
