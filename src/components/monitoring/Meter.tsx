import { formatPercent } from "../../state/format";

interface MeterProps {
  /** 0–100, o null si no se puede calcular (p. ej. total 0). */
  value: number | null;
  label: string;
  /** Umbrales de severidad: advertencia y crítico. */
  warn?: number;
  danger?: number;
  compact?: boolean;
}

/** Medidor: el relleno indica la severidad y siempre va acompañado del valor en texto. */
export default function Meter({ value, label, warn = 80, danger = 92, compact = false }: MeterProps) {
  const pct = value == null ? 0 : Math.min(100, Math.max(0, value));
  const level = value == null ? "none" : pct >= danger ? "danger" : pct >= warn ? "warn" : "ok";
  const levelText = { none: "sin dato", ok: "normal", warn: "alto", danger: "crítico" }[level];
  return (
    <div className={compact ? "meter compact" : "meter"}>
      <div
        className={`meter-track level-${level}`}
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={value == null ? undefined : Math.round(pct)}
        aria-valuetext={value == null ? `${label}: no disponible` : `${label}: ${formatPercent(value)} (${levelText})`}
      >
        <div className="meter-fill" style={{ width: `${pct}%` }} />
      </div>
      {!compact && (
        <span className={`meter-caption level-${level}`}>
          {formatPercent(value)} · {levelText}
        </span>
      )}
    </div>
  );
}
