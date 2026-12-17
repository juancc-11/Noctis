import StatusBadge from "../common/StatusBadge";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import { useQuickDiag } from "../../state/QuickDiagContext";
import { networkBadge } from "../../state/status";
import { formatClock } from "../../state/format";

/** Banner bajo la barra de contexto: avance real del diagnóstico rápido y su resultado. */
export default function QuickDiagBanner() {
  const { running, step, results, error, finishedAt, cancel, dismiss } = useQuickDiag();
  if (!running && !finishedAt && !error) return null;

  const percent = step?.percent ?? 0;
  const label = running
    ? step
      ? `Diagnóstico rápido: ${step.resultado.equipo} · ${networkBadge(step.resultado.red).text} (${step.completados} de ${step.total})`
      : "Diagnóstico rápido: comprobando el puerto SSH de cada equipo"
    : error
      ? "Diagnóstico rápido interrumpido"
      : `Diagnóstico rápido terminado a las ${formatClock(finishedAt!)}`;

  return (
    <div className="quick-diag">
      <NoctisLoadingBar
        compact
        mode="determinate"
        percent={running ? percent : 100}
        phaseLabel={label}
        status={running ? "running" : error ? "error" : "completed"}
        metricsSummary={step ? `${step.completados} de ${step.total} equipo(s) comprobados · conexión al puerto SSH desde este computador` : undefined}
        onCancel={running ? cancel : undefined}
      />
      {results.length > 0 && (
        <div className="quick-diag-results">
          {results.map((r) => (
            <span key={r.deviceId} className="quick-diag-item" title={r.detalle ?? undefined}>
              <strong>{r.equipo}</strong>
              <StatusBadge {...networkBadge(r.red)} />
              {r.tiempoMs != null && <span className="quick-diag-time">{r.tiempoMs.toFixed(0)} ms</span>}
            </span>
          ))}
          {!running && (
            <button type="button" className="btn btn-sm quick-diag-hide" onClick={dismiss}>
              Ocultar resultados
            </button>
          )}
        </div>
      )}
      {error && !running && <p className="form-message err">{error}</p>}
    </div>
  );
}
