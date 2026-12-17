import NoctisLoadingBar, { type LoadingStatus } from "../common/NoctisLoadingBar";
import { api } from "../../services/api";
import { formatBytes, formatDuration, formatSpeed } from "../../state/format";
import { isActive, useTransfers } from "../../state/TransferContext";
import type { TransferState } from "../../types/files";

const STATUS: Record<TransferState, LoadingStatus> = {
  conectando: "connecting",
  transfiriendo: "transferring",
  verificando: "verifying",
  completado: "completed",
  cancelado: "cancelled",
  error: "error",
};

const LABEL: Record<TransferState, string> = {
  conectando: "Conectando",
  transfiriendo: "Transfiriendo",
  verificando: "Verificando SHA-256",
  completado: "Completado",
  cancelado: "Cancelado",
  error: "Error",
};

/** Barra integrada bajo la barra de contexto: progreso real de cada transferencia (22, 23 y 31). */
export default function TransferBanner() {
  const { transfers } = useTransfers();
  const list = Object.values(transfers);
  if (list.length === 0) return null;
  return (
    <div className="transfer-banner">
      {list.map((t) => (
        <NoctisLoadingBar
          key={t.id}
          compact
          mode="determinate"
          percent={t.percent}
          status={STATUS[t.estado]}
          phaseLabel={`${LABEL[t.estado]} · ${t.archivo} · ${t.equipo}`}
          routeSummary={`Origen: ${t.origen} → Destino: ${t.destino}`}
          metricsSummary={`Tamaño ${formatBytes(t.totalBytes)} • Transferido ${formatBytes(t.bytes)} • Actual ${formatSpeed(
            t.velocidadActualBps,
          )} • Promedio ${formatSpeed(t.velocidadPromedioBps)} • Transcurrido ${formatDuration(t.transcurridoMs)} • Restante ${
            t.estado === "transfiriendo" ? formatDuration(t.etaMs) : "—"
          }`}
          onCancel={isActive(t) ? () => void api.cancelOperation(t.id) : undefined}
        />
      ))}
    </div>
  );
}
