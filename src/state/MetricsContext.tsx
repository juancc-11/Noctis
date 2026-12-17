import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorText } from "../services/api";
import { newOpId } from "./format";
import { useNoctis } from "./NoctisContext";
import type { DeviceMetrics, MonitorKind, MonitorResponse } from "../types/monitoring";

const HISTORY_MAX = 60;

interface Running {
  opId: string;
  kind: MonitorKind;
}

interface MetricsState {
  metrics: Record<string, DeviceMetrics>;
  /** Consultas en curso por equipo y tipo (`deviceId:tipo`). */
  running: Record<string, Running>;
  errors: Record<string, string>;
  run: (deviceId: string, kind: MonitorKind, options: { muestreoMs: number; registrar: boolean }) => Promise<MonitorResponse | null>;
  cancel: (deviceId: string, kind: MonitorKind) => Promise<void>;
}

const MetricsContext = createContext<MetricsState | null>(null);
const key = (deviceId: string, kind: MonitorKind) => `${deviceId}:${kind}`;

/** Último resultado real de cada consulta; Panel principal y Monitoreo leen el mismo dato. */
export function MetricsProvider({ children }: { children: ReactNode }) {
  const { refreshPending, refreshConnections } = useNoctis();
  const [metrics, setMetrics] = useState<Record<string, DeviceMetrics>>({});
  const [running, setRunning] = useState<Record<string, Running>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const runningRef = useRef<Record<string, Running>>({});

  const store = useCallback((deviceId: string, resp: MonitorResponse) => {
    setMetrics((prev) => {
      const cur: DeviceMetrics = prev[deviceId] ?? { cpuHistorial: [], instrucciones: [] };
      const next: DeviceMetrics = { ...cur, instrucciones: resp.instrucciones };
      const at = resp.fecha;
      if (resp.info) next.info = { valor: resp.info, fecha: at };
      if (resp.memoria) next.memoria = { valor: resp.memoria, fecha: at };
      if (resp.almacenamiento) next.almacenamiento = { valor: resp.almacenamiento, fecha: at };
      if (resp.procesos) next.procesos = { valor: resp.procesos, fecha: at };
      if (resp.cpu) {
        next.cpu = { valor: resp.cpu, fecha: at };
        next.cpuHistorial = [...cur.cpuHistorial, { fecha: at, valor: resp.cpu.porcentaje }].slice(-HISTORY_MAX);
      }
      return { ...prev, [deviceId]: next };
    });
  }, []);

  const run = useCallback<MetricsState["run"]>(
    async (deviceId, kind, { muestreoMs, registrar }) => {
      const k = key(deviceId, kind);
      if (runningRef.current[k]) return null; // no se encolan consultas iguales
      const entry = { opId: newOpId(), kind };
      runningRef.current = { ...runningRef.current, [k]: entry };
      setRunning(runningRef.current);
      try {
        const res = await api.queryMonitor(deviceId, kind, entry.opId, muestreoMs, registrar);
        if (res.resultado) store(deviceId, res.resultado);
        setErrors((prev) => {
          const next = { ...prev };
          if (res.error) next[k] = res.error;
          else delete next[k];
          return next;
        });
        if (res.error && /sesión|Conéctate/i.test(res.error)) void refreshConnections();
        return res.resultado;
      } catch (caught) {
        setErrors((prev) => ({ ...prev, [k]: errorText(caught) }));
        return null;
      } finally {
        const { [k]: _done, ...rest } = runningRef.current;
        runningRef.current = rest;
        setRunning(rest);
        if (registrar) void refreshPending();
      }
    },
    [store, refreshPending, refreshConnections],
  );

  const cancel = useCallback(async (deviceId: string, kind: MonitorKind) => {
    const entry = runningRef.current[key(deviceId, kind)];
    if (entry) await api.cancelOperation(entry.opId);
  }, []);

  const value = useMemo(() => ({ metrics, running, errors, run, cancel }), [metrics, running, errors, run, cancel]);
  return <MetricsContext.Provider value={value}>{children}</MetricsContext.Provider>;
}

export function useMetrics(): MetricsState {
  const ctx = useContext(MetricsContext);
  if (!ctx) throw new Error("useMetrics debe usarse dentro de <MetricsProvider>.");
  return ctx;
}

export function isRunning(running: Record<string, Running>, deviceId: string | undefined, kind: MonitorKind): boolean {
  return Boolean(deviceId && running[key(deviceId, kind)]);
}

export function errorFor(errors: Record<string, string>, deviceId: string | undefined, kind: MonitorKind): string | undefined {
  return deviceId ? errors[key(deviceId, kind)] : undefined;
}
