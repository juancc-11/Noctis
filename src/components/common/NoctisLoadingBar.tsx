import BeetleGlyph, { SparkStar } from "../brand/BeetleGlyph";

export type LoadingStatus =
  | "connecting"
  | "running"
  | "transferring"
  | "verifying"
  | "completed"
  | "cancelled"
  | "error";

export interface NoctisLoadingBarProps {
  mode: "determinate" | "indeterminate";
  /** Progreso real (0–100) calculado en Rust. */
  percent?: number;
  phaseLabel: string;
  /** Ej.: "18.4 MiB / 40.0 MiB • 12.6 MiB/s • ETA 2s" */
  metricsSummary?: string;
  /** Ruta de la operación, p. ej. "Origen: … → Destino: …" (transferencias). */
  routeSummary?: string;
  status: LoadingStatus;
  /** Invoca la cancelación controlada en el backend. */
  onCancel?: () => void;
  compact?: boolean;
}

const STATUS_TEXT: Record<LoadingStatus, string> = {
  connecting: "Conectando",
  running: "En curso",
  transferring: "Transfiriendo",
  verifying: "Verificando SHA-256",
  completed: "Completado",
  cancelled: "Cancelado",
  error: "Error",
};

const ACTIVE: LoadingStatus[] = ["connecting", "running", "transferring", "verifying"];

function clampPercent(value: number | undefined): number {
  if (value === undefined || !Number.isFinite(value)) return 0;
  return Math.min(100, Math.max(0, value));
}

export default function NoctisLoadingBar({
  mode,
  percent,
  phaseLabel,
  metricsSummary,
  routeSummary,
  status,
  onCancel,
  compact = false,
}: NoctisLoadingBarProps) {
  const isActive = ACTIVE.includes(status);
  const determinate = mode === "determinate";
  const value = clampPercent(percent);
  const rounded = Math.round(value);

  // Las animaciones de brillo solo existen mientras la operación está activa (libera CPU/GPU).
  const classes = [
    "noctis-loading",
    compact && "compact",
    isActive && "is-active",
    status === "verifying" && "is-verifying",
    status === "error" && "is-error",
    status === "cancelled" && "is-cancelled",
    !determinate && isActive && "is-indeterminate",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div className={classes}>
      <div className="loading-head">
        <span className="loading-phase">{phaseLabel}</span>
        <span className="loading-meta">
          <span>{STATUS_TEXT[status]}</span>
          {determinate && <strong>{rounded}%</strong>}
          {onCancel && isActive && (
            <button type="button" className="btn btn-ghost" onClick={onCancel}>
              Cancelar
            </button>
          )}
        </span>
      </div>
      <div
        className="loading-rail"
        role="progressbar"
        aria-label={phaseLabel}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={determinate ? rounded : undefined}
        aria-valuetext={determinate ? `${phaseLabel}: ${rounded}%, ${STATUS_TEXT[status]}` : `${phaseLabel}: ${STATUS_TEXT[status]}`}
      >
        <div className="loading-track">
          <div className="loading-fill" style={determinate ? { width: `${value}%` } : undefined}>
            <span className="loading-sheen" />
          </div>
        </div>
        {determinate && (
          // Ancho del relleno y posición del escarabajo dependen solo del porcentaje real
          // (con un mínimo para que el escarabajo no salga de la pista en 0 %).
          <div className="loading-tip" style={{ left: `max(46px, ${value}%)` }}>
            <span className="tip-spark"><SparkStar /></span>
            <span className="tip-trail" aria-hidden="true">
              <i><SparkStar /></i>
              <i><SparkStar /></i>
              <i><SparkStar /></i>
            </span>
            <span className="tip-beetle"><BeetleGlyph /></span>
          </div>
        )}
      </div>
      {routeSummary && (
        <div className="loading-summary" title={routeSummary}>
          {routeSummary}
        </div>
      )}
      {metricsSummary && <div className="loading-summary">{metricsSummary}</div>}
    </div>
  );
}
