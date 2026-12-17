import { ArrowRight } from "lucide-react";
import type { CSSProperties } from "react";
import NoctisEmblem from "../brand/NoctisEmblem";
import { SECTIONS } from "../../data/sections";
import { useNoctis } from "../../state/NoctisContext";

interface HomeProps {
  onNavigate: (index: number) => void;
}

/** Pantalla de inicio: una tarjeta por sección, con acceso directo. */
export default function Home({ onNavigate }: HomeProps) {
  const { student, devices } = useNoctis();

  return (
    <section aria-labelledby="home-title">
      <header className="home-hero glass-card">
        <NoctisEmblem size={88} glow />
        <div>
          <div className="section-kicker">Noctis Diagnostic Suite</div>
          <h1 id="home-title">{student ? `Hola, ${student.nombreCompleto}` : "Bienvenido a Noctis"}</h1>
          <p className="muted">
            {devices.length === 0
              ? "Empieza en Equipos y conexiones: crea tu perfil y agrega tus equipos."
              : `${devices.length} equipo(s) en el inventario. Elige una sección para continuar.`}
          </p>
        </div>
      </header>

      <div className="home-grid">
        {SECTIONS.map((section, index) => {
          const Icon = section.icon;
          // Desfase por tarjeta para que los destellos no se muevan sincronizados.
          const style = { "--card-delay": `${index * -0.9}s` } as CSSProperties;
          return (
            <button
              type="button"
              key={section.title}
              className="home-card"
              style={style}
              onClick={() => onNavigate(index)}
              aria-label={`Abrir ${section.title}`}
            >
              <span className="home-card-glow" aria-hidden="true" />
              <span className="home-card-top">
                <span className="home-icon">
                  <Icon size={30} strokeWidth={1.6} aria-hidden="true" />
                  <span className="home-icon-star" aria-hidden="true" />
                </span>
                <span className="home-card-number">{String(index + 1).padStart(2, "0")}</span>
              </span>
              <span className="home-card-title">{section.title}</span>
              <span className="home-card-desc">{section.description}</span>
              <span className="home-card-tags">
                {section.actions.map((action) => (
                  <span className="tag" key={action.number} title={action.name}>
                    {action.number}
                  </span>
                ))}
              </span>
              <span className="home-card-go">
                Abrir <ArrowRight size={16} aria-hidden="true" />
              </span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
