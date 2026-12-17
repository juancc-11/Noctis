import StatusBadge, { type StatusTone } from "../common/StatusBadge";
import { formatBytes, formatDuration, formatSpeed } from "../../state/format";
import type { Integrity, TransferReport, TransferState } from "../../types/files";

const STATE: Record<TransferState, { text: string; tone: StatusTone }> = {
  conectando: { text: "Conectando", tone: "info" },
  transfiriendo: { text: "Transfiriendo", tone: "info" },
  verificando: { text: "Verificando", tone: "info" },
  completado: { text: "Completado", tone: "success" },
  cancelado: { text: "Cancelado", tone: "neutral" },
  error: { text: "Error", tone: "error" },
};

const INTEGRITY: Record<Integrity, { text: string; tone: StatusTone }> = {
  verificada: { text: "Integridad verificada (SHA-256 coincide)", tone: "success" },
  no_coincide: { text: "SHA-256 no coincide", tone: "error" },
  no_verificada: { text: "Integridad no verificada", tone: "warning" },
};

/** Resumen de una transferencia: tiempos separados, velocidad, sumas de origen y destino. */
export default function TransferReportView({ report, title }: { report: TransferReport; title: string }) {
  return (
    <div className="result-card" style={{ marginTop: 12 }}>
      <header>
        <h3>
          {title}: {report.archivo}
        </h3>
        <span className="input-row" style={{ flex: "none" }}>
          <StatusBadge {...STATE[report.estado]} />
          <StatusBadge {...INTEGRITY[report.integridad]} />
        </span>
      </header>
      <dl className="kv">
        <dt>Equipo</dt>
        <dd>{report.equipo}</dd>
        <dt>Origen</dt>
        <dd className="mono copyable" title="Clic para copiar">
          {report.origen || "—"}
        </dd>
        <dt>Destino</dt>
        <dd className="mono copyable" title="Clic para copiar">
          {report.destino || "—"}
        </dd>
        <dt>Bytes</dt>
        <dd>
          {report.bytes.toLocaleString("es")} de {report.totalBytes.toLocaleString("es")} ({formatBytes(report.totalBytes)})
        </dd>
        <dt>Tiempos</dt>
        <dd>
          conexión {formatDuration(report.tiempoConexionMs)} · transferencia {formatDuration(report.tiempoTransferenciaMs)} · verificación{" "}
          {formatDuration(report.tiempoVerificacionMs)}
        </dd>
        <dt>Velocidad promedio</dt>
        <dd>{report.velocidadPromedioBps == null ? "—" : formatSpeed(report.velocidadPromedioBps)}</dd>
        <dt>SHA-256 origen</dt>
        <dd className="hash copyable" title="Clic para copiar">
          {report.sha256Origen ?? "—"}
        </dd>
        <dt>SHA-256 destino</dt>
        <dd className="hash copyable" title="Clic para copiar">
          {report.sha256Destino ?? "—"}
        </dd>
      </dl>
      <p className="subtle">
        La velocidad depende también de discos, protocolo y carga; no equivale a la capacidad del enlace. 1 MiB = 1 048 576 bytes.
      </p>
      {report.instrucciones.length > 0 && (
        <details className="instructions">
          <summary>Instrucciones de verificación ({report.instrucciones.length})</summary>
          <pre className="code-block copyable" title="Clic para copiar">
            {report.instrucciones.join("\n\n")}
          </pre>
        </details>
      )}
    </div>
  );
}
