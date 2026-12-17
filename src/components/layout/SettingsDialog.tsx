import { useState } from "react";
import { Settings } from "lucide-react";
import { applyCursorTheme, CURSOR_THEMES, readCursorTheme, type CursorTheme } from "../../state/cursorTheme";

/** Ventana de Configuración: preferencias de apariencia del cliente (se guardan en este equipo). */
export default function SettingsDialog({ onClose }: { onClose: () => void }) {
  const [theme, setTheme] = useState<CursorTheme>(readCursorTheme);

  function choose(next: CursorTheme) {
    setTheme(next);
    applyCursorTheme(next);
  }

  return (
    <div className="dialog-backdrop" role="presentation" onClick={onClose} onKeyDown={(e) => e.key === "Escape" && onClose()}>
      <section className="glass-card about-dialog" role="dialog" aria-modal="true" aria-label="Configuración" onClick={(e) => e.stopPropagation()}>
        <header className="about-head">
          <Settings size={40} strokeWidth={1.6} aria-hidden="true" className="settings-icon" />
          <div>
            <h2>Configuración</h2>
            <p className="muted">Apariencia de Noctis en este computador. El cambio se aplica al instante y se conserva al reiniciar.</p>
          </div>
        </header>

        <fieldset className="cursor-picker">
          <legend>Estilo del cursor</legend>
          {CURSOR_THEMES.map((t) => (
            <label key={t.id} className={theme === t.id ? "cursor-option active" : "cursor-option"} data-preview={t.id}>
              <input type="radio" name="cursor-theme" value={t.id} checked={theme === t.id} onChange={() => choose(t.id)} />
              <span className={`cursor-swatch swatch-${t.id}`} aria-hidden="true" />
              <span>
                <strong>{t.nombre}</strong>
                <small>{t.descripcion}</small>
              </span>
            </label>
          ))}
        </fieldset>

        <div className="dialog-actions">
          <button type="button" className="btn btn-primary" onClick={onClose} autoFocus>
            Cerrar
          </button>
        </div>
      </section>
    </div>
  );
}
