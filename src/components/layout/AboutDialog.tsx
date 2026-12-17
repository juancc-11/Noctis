import NoctisEmblem from "../brand/NoctisEmblem";
import { ABOUT } from "../../data/about";

/** Ficha "Acerca de": nombre, versión, autor, propósito, compatibilidad y créditos. */
export default function AboutDialog({ onClose }: { onClose: () => void }) {
  return (
    <div className="dialog-backdrop" role="presentation" onClick={onClose} onKeyDown={(e) => e.key === "Escape" && onClose()}>
      <section className="glass-card about-dialog" role="dialog" aria-modal="true" aria-label="Acerca de Noctis" onClick={(e) => e.stopPropagation()}>
        <header className="about-head">
          <NoctisEmblem size={84} glow />
          <div>
            <h2>
              {ABOUT.nombre} <span className="subtle">v{ABOUT.version}</span>
            </h2>
            <p className="muted">{ABOUT.proposito}</p>
          </div>
        </header>
        <dl className="kv">
          <dt>Autor</dt>
          <dd>{ABOUT.autor || <span className="subtle">Pendiente de completar (src/data/about.ts)</span>}</dd>
          <dt>Nombre</dt>
          <dd>{ABOUT.significado}</dd>
          <dt>Compatibilidad</dt>
          <dd>
            {ABOUT.compatibilidad.map((c) => (
              <div key={c}>{c}</div>
            ))}
          </dd>
          <dt>Créditos</dt>
          <dd>
            {ABOUT.creditos.map((c) => (
              <div key={c}>{c}</div>
            ))}
          </dd>
        </dl>


        <div className="dialog-actions">
          <button type="button" className="btn btn-primary" onClick={onClose} autoFocus>
            Cerrar
          </button>
        </div>
      </section>
    </div>
  );
}
