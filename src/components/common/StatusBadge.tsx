export type StatusTone = "success" | "warning" | "error" | "info" | "neutral";

interface StatusBadgeProps {
  /** Texto obligatorio: ningún estado se comunica solo con color. */
  text: string;
  tone?: StatusTone;
  /** Dimensión del estado, p. ej. "Red" o "Sesión". */
  label?: string;
}

export default function StatusBadge({ text, tone = "neutral", label }: StatusBadgeProps) {
  return (
    <span className={`status-badge status-${tone}`}>
      <span className="dot" aria-hidden="true" />
      {label && <span className="badge-label">{label}:</span>}
      {text}
    </span>
  );
}
