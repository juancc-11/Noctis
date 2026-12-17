import { useState } from "react";
import { api, errorText } from "../services/api";
import { useNoctis } from "./NoctisContext";
import type { ConnectReport } from "../types/inventory";

/**
 * Conecta «Este equipo» mediante el puente local de Noctis (127.0.0.1, sin OpenSSH Server).
 * El backend crea o actualiza el equipo en el inventario; aquí se refleja y se selecciona.
 */
export function useConnectLocal() {
  const { setDevices, selectDevice, applyConnectReport, refreshPending } = useNoctis();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<ConnectReport | null>(null);

  async function connectLocal() {
    setBusy(true);
    setError(null);
    try {
      const res = await api.connectLocal();
      const snapshot = await api.getSession();
      setDevices(snapshot.equipos);
      const local = snapshot.equipos.find((d) => d.local);
      if (local) {
        selectDevice(local.id);
        applyConnectReport(local.id, res.resultado);
      }
      setReport(res.resultado);
      if (res.estado !== "completado") setError(res.error ?? "No se pudo conectar este equipo.");
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(false);
      void refreshPending();
    }
  }

  return { busy, error, report, connectLocal };
}
