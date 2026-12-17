import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import type { PreferencesInput } from "../../types/init";

const toSeconds = (ms: number) => String(ms / 1000);
const toMs = (s: string) => Math.round(Number(s.replace(",", ".")) * 1000);

/** Carpeta local, rutas base del laboratorio, usuario y tiempos de espera configurables. */
export default function WorkspaceCard() {
  const { preferences, setPreferences } = useNoctis();
  const [carpeta, setCarpeta] = useState(preferences.carpetaLocal ?? "");
  const [rutaWin, setRutaWin] = useState(preferences.rutaBaseWindows);
  const [rutaLinux, setRutaLinux] = useState(preferences.rutaBaseLinux);
  const [usuario, setUsuario] = useState(preferences.usuarioPredeterminado);
  const [conexion, setConexion] = useState(toSeconds(preferences.timeoutConexionMs));
  const [operacion, setOperacion] = useState(toSeconds(preferences.timeoutOperacionMs));
  const [intervalo, setIntervalo] = useState(toSeconds(preferences.intervaloMonitoreoMs));
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => setCarpeta(preferences.carpetaLocal ?? ""), [preferences.carpetaLocal]);

  const input: PreferencesInput = {
    carpetaLocal: carpeta.trim() || null,
    rutaBaseWindows: rutaWin,
    rutaBaseLinux: rutaLinux,
    usuarioPredeterminado: usuario,
    timeoutConexionMs: toMs(conexion),
    timeoutOperacionMs: toMs(operacion),
    intervaloMonitoreoMs: toMs(intervalo),
  };
  const dirty =
    input.carpetaLocal !== preferences.carpetaLocal ||
    input.rutaBaseWindows !== preferences.rutaBaseWindows ||
    input.rutaBaseLinux !== preferences.rutaBaseLinux ||
    input.usuarioPredeterminado !== preferences.usuarioPredeterminado ||
    input.timeoutConexionMs !== preferences.timeoutConexionMs ||
    input.timeoutOperacionMs !== preferences.timeoutOperacionMs ||
    input.intervaloMonitoreoMs !== preferences.intervaloMonitoreoMs;
  const numbersValid = [input.timeoutConexionMs, input.timeoutOperacionMs, input.intervaloMonitoreoMs].every(Number.isFinite);

  async function chooseFolder() {
    const selected = await open({ directory: true, multiple: false, title: "Carpeta local de trabajo de Noctis" });
    if (typeof selected === "string") setCarpeta(selected);
  }

  async function save() {
    setBusy(true);
    setMessage(null);
    try {
      const res = await api.savePreferences(input);
      if (res.estado === "completado" && res.resultado) {
        setPreferences(res.resultado);
        setMessage({ ok: true, text: "Configuración guardada." });
      } else {
        setMessage({ ok: false, text: res.error ?? "No se pudo guardar." });
      }
    } catch (caught) {
      setMessage({ ok: false, text: errorText(caught) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <article className="glass-card span-7">
      <div className="card-title">
        <h2>Carpetas y tiempos de espera</h2>
        <span className="hint">Se guardan sin contraseñas</span>
      </div>
      <div className="form-grid">
        <label className="field full">
          <span>Carpeta local de trabajo (se crea &lt;ID&gt;/Recuperados)</span>
          <span className="input-row">
            <input className="input mono" value={carpeta} readOnly placeholder="Sin configurar" />
            <button type="button" className="btn" onClick={() => void chooseFolder()}>
              Elegir carpeta…
            </button>
          </span>
        </label>
        <label className="field">
          <span>Ruta base en Windows</span>
          <input className="input mono" value={rutaWin} onChange={(e) => setRutaWin(e.target.value)} spellCheck={false} />
        </label>
        <label className="field">
          <span>Ruta base en Linux</span>
          <input className="input mono" value={rutaLinux} onChange={(e) => setRutaLinux(e.target.value)} spellCheck={false} />
        </label>
        <label className="field">
          <span>Usuario predeterminado</span>
          <input className="input mono" value={usuario} onChange={(e) => setUsuario(e.target.value)} spellCheck={false} autoComplete="off" />
        </label>
        <label className="field">
          <span>Espera de conexión (s)</span>
          <input className="input" type="number" min={3} max={60} step={0.5} value={conexion} onChange={(e) => setConexion(e.target.value)} />
        </label>
        <label className="field">
          <span>Espera de operación (s)</span>
          <input className="input" type="number" min={1} max={600} step={1} value={operacion} onChange={(e) => setOperacion(e.target.value)} />
        </label>
        <label className="field">
          <span>Intervalo de monitoreo (s)</span>
          <input className="input" type="number" min={1} max={3600} step={1} value={intervalo} onChange={(e) => setIntervalo(e.target.value)} />
        </label>
      </div>
      <div className="form-actions">
        {message && <span className={message.ok ? "form-message ok" : "form-message err"}>{message.text}</span>}
        <button type="button" className="btn btn-primary" disabled={!dirty || !numbersValid || busy} onClick={() => void save()}>
          {busy ? "Guardando…" : "Guardar configuración"}
        </button>
      </div>
    </article>
  );
}
