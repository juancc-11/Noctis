import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorText } from "../services/api";
import { listenNoctis } from "../services/noctisClient";
import { newOpId } from "./format";
import { useNoctis } from "./NoctisContext";
import { useMetrics } from "./MetricsContext";
import { SCAN_EVENT, type ScanResult, type ScanStep } from "../types/network";

interface QuickDiagState {
  running: boolean;
  step: ScanStep | null;
  results: ScanResult[];
  error: string | null;
  finishedAt: string | null;
  start: () => Promise<void>;
  cancel: () => void;
  dismiss: () => void;
}

const QuickDiagContext = createContext<QuickDiagState | null>(null);

/**
 * Diagnóstico rápido (acción 1): disponibilidad de red real de todos los equipos
 * (eventos `diag://scan-step`) y, para los equipos con sesión, resumen de recursos (acción 2).
 */
export function QuickDiagProvider({ children }: { children: ReactNode }) {
  const { setNetworkState, connections, refreshPending } = useNoctis();
  const { run } = useMetrics();
  const [running, setRunning] = useState(false);
  const [step, setStep] = useState<ScanStep | null>(null);
  const [results, setResults] = useState<ScanResult[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [finishedAt, setFinishedAt] = useState<string | null>(null);
  const opRef = useRef<string | null>(null);

  const start = useCallback(async () => {
    if (opRef.current) return;
    const opId = newOpId();
    opRef.current = opId;
    setRunning(true);
    setStep(null);
    setResults([]);
    setError(null);
    setFinishedAt(null);
    const unlisten = await listenNoctis<ScanStep>(SCAN_EVENT, ({ payload }) => {
      setStep(payload);
      setResults((prev) => [...prev.filter((r) => r.deviceId !== payload.resultado.deviceId), payload.resultado]);
      setNetworkState(payload.resultado.deviceId, payload.resultado.red);
    });
    try {
      const res = await api.quickDiagnosis(opId);
      if (res.resultado) {
        setResults(res.resultado.resultados);
        res.resultado.resultados.forEach((r) => setNetworkState(r.deviceId, r.red));
        setFinishedAt(res.resultado.fecha);
        // Recursos reales de los equipos con sesión autenticada (mismo dato que Monitoreo).
        if (!res.resultado.cancelado) {
          Object.values(connections)
            .filter((c) => c.activa)
            .forEach((c) => void run(c.deviceId, "resumen", { muestreoMs: 1000, registrar: true }));
        }
      }
      setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      unlisten();
      opRef.current = null;
      setRunning(false);
      void refreshPending();
    }
  }, [setNetworkState, connections, run, refreshPending]);

  const cancel = useCallback(() => {
    if (opRef.current) void api.cancelOperation(opRef.current);
  }, []);

  const dismiss = useCallback(() => {
    setStep(null);
    setResults([]);
    setError(null);
    setFinishedAt(null);
  }, []);

  const value = useMemo(
    () => ({ running, step, results, error, finishedAt, start, cancel, dismiss }),
    [running, step, results, error, finishedAt, start, cancel, dismiss],
  );
  return <QuickDiagContext.Provider value={value}>{children}</QuickDiagContext.Provider>;
}

export function useQuickDiag(): QuickDiagState {
  const ctx = useContext(QuickDiagContext);
  if (!ctx) throw new Error("useQuickDiag debe usarse dentro de <QuickDiagProvider>.");
  return ctx;
}
