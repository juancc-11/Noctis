import { useEffect, useState } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import TargetPicker from "./TargetPicker";
import { api, errorText } from "../../services/api";
import { formatClock, newOpId } from "../../state/format";
import { useNoctis } from "../../state/NoctisContext";
import type { ConnectivityMethod, ConnectivityReport } from "../../types/network";

const ms = (v: number | null) => (v == null ? "—" : v < 1 ? "< 1 ms" : `${v.toLocaleString("es", { maximumFractionDigits: 2 })} ms`);
const STATE = {
  responde: { text: "Responde", tone: "success" as const },
  parcial: { text: "Pérdida parcial", tone: "warning" as const },
  sin_respuesta: { text: "Sin respuesta", tone: "warning" as const },
};

/** Acción 14: probar conectividad desde este computador, con método y tiempos explícitos. */
export default function ConnectivityCard() {
  const { devices, selectedDevice } = useNoctis();
  const [target, setTarget] = useState(selectedDevice?.id ?? devices[0]?.id ?? "");
  const [manual, setManual] = useState(devices.length === 0);
  const [metodo, setMetodo] = useState<ConnectivityMethod>("icmp");
  const [puerto, setPuerto] = useState(22);
  const [intentos, setIntentos] = useState(4);
  const [espera, setEspera] = useState(2);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [history, setHistory] = useState<ConnectivityReport[]>([]);

  useEffect(() => {
    if (!manual && selectedDevice) setTarget(selectedDevice.id);
  }, [selectedDevice, manual]);

  const minWait = metodo === "tcp" ? 3 : 0.5;
  async function run() {
    const opId = newOpId();
    setBusy(opId);
    setError(null);
    try {
      const res = await api.testConnectivity(target.trim(), metodo, metodo === "tcp" ? puerto : null, intentos, Math.round(Math.max(espera, minWait) * 1000), opId);
      if (res.resultado) setHistory((h) => [res.resultado!, ...h].slice(0, 8));
      setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  const last = history[0];
  return (
    <article className="glass-card span-7">
      <div className="card-title">
        <h2>
          Probar conectividad
        </h2>
        <span className="hint">Origen: este computador</span>
      </div>
      <div className="form-grid">
        <TargetPicker value={target} manual={manual} onChange={(v, m) => { setTarget(v); setManual(m); }} />
        <label className="field">
          <span>Método</span>
          <select className="input" value={metodo} onChange={(e) => { setMetodo(e.target.value as ConnectivityMethod); if (e.target.value === "tcp" && espera < 3) setEspera(3); }}>
            <option value="icmp">Eco ICMP (ping)</option>
            <option value="tcp">Conexión TCP a un puerto</option>
          </select>
        </label>
        {metodo === "tcp" && (
          <label className="field">
            <span>Puerto TCP</span>
            <input className="input" type="number" min={1} max={65535} value={puerto} onChange={(e) => setPuerto(Number(e.target.value))} />
          </label>
        )}
        <label className="field">
          <span>Intentos</span>
          <input className="input" type="number" min={1} max={10} value={intentos} onChange={(e) => setIntentos(Number(e.target.value))} />
        </label>
        <label className="field">
          <span>Espera por intento (s)</span>
          <input className="input" type="number" min={minWait} max={10} step={0.5} value={espera} onChange={(e) => setEspera(Number(e.target.value))} />
        </label>
      </div>
      <div className="form-actions">
        {busy && <NoctisOrbitLoader size={30} label="Probando conectividad" />}
        {busy ? (
          <button type="button" className="btn btn-danger" onClick={() => void api.cancelOperation(busy)}>
            Cancelar
          </button>
        ) : (
          <button type="button" className="btn btn-primary" disabled={!target.trim()} onClick={() => void run()}>
            Probar
          </button>
        )}
      </div>
      {error && <ErrorCard message={error} nextStep="Revisa el destino: debe ser una dirección IPv4 de tu red local." />}
      {last && (
        <div className="stack" style={{ marginTop: 12 }}>
          <div className="input-row" style={{ alignItems: "center", flexWrap: "wrap" }}>
            <StatusBadge {...STATE[last.estado]} />
            {last.cancelada && <StatusBadge text="Cancelada" tone="neutral" />}
            <span className="mono">
              {last.destino} ({last.ip}
              {last.puerto ? `:${last.puerto}` : ""})
            </span>
          </div>
          <p className="muted">{last.interpretacion}</p>
          <dl className="kv">
            <dt>Método</dt>
            <dd>{last.descripcionMetodo}</dd>
            <dt>Recibidos</dt>
            <dd>
              {last.recibidos} de {last.enviados} ({last.perdidaPct.toLocaleString("es", { maximumFractionDigits: 0 })} % de pérdida)
            </dd>
            <dt>Tiempo mín. / prom. / máx.</dt>
            <dd>
              {ms(last.minimoMs)} / {ms(last.promedioMs)} / {ms(last.maximoMs)}
            </dd>
          </dl>
          <div className="chips">
            {last.intentos.map((a) => (
              <span key={a.numero} className={a.respondio ? "chip chip-ok" : "chip chip-warn"} title={a.detalle ?? undefined}>
                #{a.numero}: {a.respondio ? ms(a.tiempoMs) : "sin respuesta"}
              </span>
            ))}
          </div>
        </div>
      )}
      {history.length > 1 && (
        <details className="instructions">
          <summary>Pruebas anteriores de esta sesión ({history.length - 1})</summary>
          <ul className="data-list">
            {history.slice(1).map((h) => (
              <li key={h.fecha + h.ip + h.metodo}>
                <span>
                  {formatClock(h.fecha)} · {h.destino} · {h.metodo === "icmp" ? "ICMP" : `TCP ${h.puerto}`}
                </span>
                <span>
                  {STATE[h.estado].text} · {ms(h.promedioMs)}
                </span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </article>
  );
}
