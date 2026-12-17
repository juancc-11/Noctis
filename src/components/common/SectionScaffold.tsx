import type { ReactNode } from "react";
import StatusBadge from "./StatusBadge";
import { SECTIONS, type ActionStatus } from "../../data/sections";
import type { StatusTone } from "./StatusBadge";

const STATUS_BADGE: Record<ActionStatus, { text: string; tone: StatusTone }> = {
  disponible: { text: "Disponible", tone: "success" },
  parcial: { text: "Parcial", tone: "info" },
  pendiente: { text: "En desarrollo", tone: "neutral" },
};

interface SectionScaffoldProps {
  index: number;
  /** Contenido real de la sección; si falta, se muestra el mapa de acciones. */
  children?: ReactNode;
  /** Requisito que falta para operar en esta sección. */
  requirement?: string;
}

/** Encabezado común y mapa de acciones de cada sección. */
export default function SectionScaffold({ index, children, requirement }: SectionScaffoldProps) {
  const section = SECTIONS[index];
  return (
    <section aria-labelledby={`section-title-${index}`}>
      <header className="section-header">
        <div>
          <div className="section-kicker">Sección {index + 1}</div>
          <h1 id={`section-title-${index}`}>{section.title}</h1>
          <p>{section.description}</p>
        </div>
        {requirement && <StatusBadge label="Requisito" text={requirement} tone="warning" />}
      </header>

      <div className="bento">
        {children}
        <article className="glass-card span-12">
          <div className="card-title">
            <h2>Funciones de esta sección</h2>
            <span className="hint">{section.actions.length} funciones disponibles</span>
          </div>
          <div className="action-grid">
            {section.actions.map((action) => (
              <div className="action-tile" key={action.number}>
                <header>
                  <span className="action-number">N.º {action.number}</span>
                  <StatusBadge {...STATUS_BADGE[action.status ?? "pendiente"]} />
                </header>
                <h3>{action.name}</h3>
                <p>{action.summary}</p>
              </div>
            ))}
          </div>
        </article>
      </div>
    </section>
  );
}
