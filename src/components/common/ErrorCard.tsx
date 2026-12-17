import type { ReactNode } from "react";

interface ErrorCardProps {
  title?: string;
  /** Qué ocurrió, en lenguaje comprensible. */
  message: string;
  /** Siguiente paso recomendado. */
  nextStep: string;
  actions?: ReactNode;
}

export default function ErrorCard({ title = "Error", message, nextStep, actions }: ErrorCardProps) {
  return (
    <section className="error-card" role="alert">
      <strong>{title}</strong>
      <p>{message}</p>
      <p className="next-step">Siguiente paso: {nextStep}</p>
      {actions && <div className="actions">{actions}</div>}
    </section>
  );
}
