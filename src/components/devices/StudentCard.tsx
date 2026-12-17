import { useState, type FormEvent } from "react";
import StatusBadge from "../common/StatusBadge";
import { api, errorText } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import { formatTime } from "../../state/status";

/** Acción 6: identificar al estudiante antes de actuar sobre los equipos. */
export default function StudentCard() {
  const { student, setStudent, preferences, connections, refreshPending } = useNoctis();
  const last = preferences.ultimoEstudiante;
  const [editing, setEditing] = useState(!student);
  const [nombre, setNombre] = useState(student?.nombreCompleto ?? last?.nombreCompleto ?? "");
  const [grupo, setGrupo] = useState(student?.grupo ?? last?.grupo ?? "");
  const [id, setId] = useState(student?.id ?? last?.id ?? "");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  const connected = Object.keys(connections).length > 0;
  const complete = nombre.trim() && grupo.trim() && id.trim();

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setMessage(null);
    try {
      const res = await api.registerStudent({ nombreCompleto: nombre, grupo, id });
      if (res.estado === "completado" && res.resultado) {
        setStudent(res.resultado);
        setEditing(false);
        setMessage({ ok: true, text: `Perfil guardado (${res.tiempo} ms).` });
        void refreshPending();
      } else {
        setMessage({ ok: false, text: res.error ?? "No se pudo registrar." });
      }
    } catch (caught) {
      setMessage({ ok: false, text: errorText(caught) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <article className="glass-card span-5">
      <div className="card-title">
        <h2>Tu perfil</h2>
        <StatusBadge text={student ? "Activo" : "Sin perfil"} tone={student ? "success" : "warning"} />
      </div>

      {student && !editing ? (
        <div className="stack">
          <dl className="kv">
            <dt>Nombre</dt>
            <dd>{student.nombreCompleto}</dd>
            <dt>Equipo de trabajo</dt>
            <dd>{student.grupo}</dd>
            <dt>Identificador</dt>
            <dd className="mono">{student.id}</dd>
            <dt>Sesión</dt>
            <dd className="mono">{student.sesion}</dd>
            <dt>Registrado</dt>
            <dd>{formatTime(student.registradoEn)}</dd>
          </dl>
          <div className="form-actions">
            {connected && <span className="hint">Cierra las conexiones para cambiar de perfil.</span>}
            <button type="button" className="btn btn-sm" disabled={connected} onClick={() => setEditing(true)}>
              Cambiar perfil
            </button>
          </div>
        </div>
      ) : (
        <form onSubmit={submit}>
          <div className="form-grid">
            <label className="field full">
              <span>Nombre completo</span>
              <input className="input" value={nombre} onChange={(e) => setNombre(e.target.value)} placeholder="Alonso Martínez" maxLength={80} autoComplete="off" />
            </label>
            <label className="field">
              <span>Equipo de trabajo o área</span>
              <input className="input" value={grupo} onChange={(e) => setGrupo(e.target.value)} placeholder="Soporte técnico" maxLength={30} autoComplete="off" />
            </label>
            <label className="field">
              <span>Identificador</span>
              <input className="input mono" value={id} onChange={(e) => setId(e.target.value)} placeholder="AMartinez" maxLength={40} autoComplete="off" spellCheck={false} />
            </label>
            <small className="full subtle">
              Será el nombre de tu carpeta en cada equipo: letras sin tilde, números, guion o guion bajo.
            </small>
          </div>
          <div className="form-actions">
            {student && (
              <button type="button" className="btn btn-ghost" onClick={() => setEditing(false)}>
                Cancelar
              </button>
            )}
            <button type="submit" className="btn btn-primary" disabled={!complete || busy}>
              {busy ? "Guardando…" : "Guardar perfil"}
            </button>
          </div>
        </form>
      )}
      {message && <p className={message.ok ? "form-message ok" : "form-message err"}>{message.text}</p>}
    </article>
  );
}
