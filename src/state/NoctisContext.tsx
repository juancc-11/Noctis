import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { api } from "../services/api";
import type { ConnectionInfo, ConnectReport, Device, NetworkState, StudentIdentity } from "../types/inventory";
import type { InitSummary, Preferences } from "../types/init";

interface NoctisState {
  summary: InitSummary;
  devices: Device[];
  preferences: Preferences;
  student: StudentIdentity | null;
  connections: Record<string, ConnectionInfo>;
  /** Resultado de red de la última prueba por equipo (independiente de la sesión). */
  networkStates: Record<string, NetworkState>;
  pendingCount: number;
  selectedDevice: Device | null;
  selectDevice: (id: string | null) => void;
  setDevices: (devices: Device[]) => void;
  setPreferences: (prefs: Preferences) => void;
  setStudent: (student: StudentIdentity) => void;
  applyConnectReport: (deviceId: string, report: ConnectReport | null) => void;
  setNetworkState: (deviceId: string, state: NetworkState) => void;
  refreshConnections: () => Promise<void>;
  refreshPending: () => Promise<void>;
}

const NoctisContext = createContext<NoctisState | null>(null);
const POLL_MS = 4000;

export function NoctisProvider({ summary, children }: { summary: InitSummary; children: ReactNode }) {
  const [devices, setDevicesState] = useState<Device[]>(summary.equipos);
  const [preferences, setPreferences] = useState<Preferences>(summary.preferencias);
  const [student, setStudent] = useState<StudentIdentity | null>(null);
  const [connections, setConnections] = useState<Record<string, ConnectionInfo>>({});
  const [networkStates, setNetworkStates] = useState<Record<string, NetworkState>>({});
  const [pendingCount, setPendingCount] = useState(0);
  const [selectedId, setSelectedId] = useState<string | null>(summary.equipos[0]?.id ?? null);

  const refreshConnections = useCallback(async () => {
    const list = await api.listConnections();
    setConnections(Object.fromEntries(list.map((c) => [c.deviceId, c])));
  }, []);

  const refreshPending = useCallback(async () => {
    const res = await api.getEvidence(1);
    if (res.resultado) setPendingCount(res.resultado.pendientes.length);
  }, []);

  // Estado inicial real del backend (por si la ventana se recargó con sesiones abiertas).
  useEffect(() => {
    void api.getSession().then((snap) => {
      setStudent(snap.estudiante);
      setConnections(Object.fromEntries(snap.conexiones.map((c) => [c.deviceId, c])));
    });
    void refreshPending();
  }, [refreshPending]);

  // Detecta sesiones perdidas (cable, reinicio remoto) sin suponer que siguen activas.
  const hasConnections = Object.keys(connections).length > 0;
  useEffect(() => {
    if (!hasConnections) return;
    const timer = window.setInterval(() => void refreshConnections().catch(() => undefined), POLL_MS);
    return () => window.clearInterval(timer);
  }, [hasConnections, refreshConnections]);

  const setDevices = useCallback((list: Device[]) => {
    setDevicesState(list);
    setSelectedId((current) => (current && list.some((d) => d.id === current) ? current : list[0]?.id ?? null));
  }, []);

  const applyConnectReport = useCallback((deviceId: string, report: ConnectReport | null) => {
    const red = report?.red;
    if (red) setNetworkStates((prev) => ({ ...prev, [deviceId]: red }));
    const conexion = report?.conexion;
    if (conexion) setConnections((prev) => ({ ...prev, [deviceId]: conexion }));
  }, []);

  const setNetworkState = useCallback((deviceId: string, state: NetworkState) => {
    setNetworkStates((prev) => ({ ...prev, [deviceId]: state }));
  }, []);

  const value = useMemo<NoctisState>(
    () => ({
      summary,
      devices,
      preferences,
      student,
      connections,
      networkStates,
      pendingCount,
      selectedDevice: devices.find((d) => d.id === selectedId) ?? null,
      selectDevice: setSelectedId,
      setDevices,
      setPreferences,
      setStudent,
      applyConnectReport,
      setNetworkState,
      refreshConnections,
      refreshPending,
    }),
    [summary, devices, preferences, student, connections, networkStates, pendingCount, selectedId, setDevices, applyConnectReport, setNetworkState, refreshConnections, refreshPending],
  );

  return <NoctisContext.Provider value={value}>{children}</NoctisContext.Provider>;
}

export function useNoctis(): NoctisState {
  const ctx = useContext(NoctisContext);
  if (!ctx) throw new Error("useNoctis debe usarse dentro de <NoctisProvider>.");
  return ctx;
}
