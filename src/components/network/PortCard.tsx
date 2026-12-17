import { useEffect, useState } from "react";
import StatusBadge, { type StatusTone } from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import TargetPicker from "./TargetPicker";
import { api, errorText } from "../../services/api";
import { formatClock } from "../../state/format";
import { useNoctis } from "../../state/NoctisContext";
import type { PortReport, PortState } from "../../types/network";

const STATE: Record<PortState, { text: string; tone: StatusTone }> = {
  aceptada: { text: "Conexión aceptada", tone: "success" },
  rechazada: { text: "Conexión rechazada", tone: "error" },
  sin_respuesta: { text: "Sin respuesta (indeterminado)", tone: "warning" },
  inalcanzable: { text: "Inalcanzable (indeterminado)", tone: "warning" },
};

/** Acción 15: comprobar un puerto TCP autorizado (aceptada / rechazada / indeterminada). */
export default function PortCard() {
  const { devices, selectedDevice } = useNoctis();
  const [target, setTarget] = useState(selectedDevice?.id ?? devices[0]?.id ?? "");
  const [manual, setManual] = useState(devices.length === 0);
  const [puerto, setPuerto] = useState(22);
  const [espera, setEspera] = useState(3);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [history, setHistory] = useState<PortReport[]>([]);

  useEffect(() => {
    if (!manual && selectedDevice) setTarget(selectedDevice.id);
  }, [selectedDevice, manual]);

  async function check() {
    setBusy(true);
    setError(null);
    try {
      const res = await api.checkPort(target.trim(), puerto, Math.round(Math.max(3, espera) * 1000));
      if (res.resultado) setHistory((h) => [res.resultado!, ...h].slice(0, 10));
      setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <article className="glass-card span-5">
      <div className="card-title">
        <h2>
          Comprobar puerto
        </h2>
        <span className="hint">TCP desde este computador</span>
      </div>
      <div className="form-grid">
        <TargetPicker value={target} manual={manual} onChange={(v, m) => { setTarget(v); setManual(m); }} />
        <label className="field">
          <span>Puerto TCP</span>
          <input className="input" type="number" min={1} max={65535} value={puerto} onChange={(e) => setPuerto(Number(e.target.value))} />
        </label>
        <label className="field">
          <span>Espera (s, mínimo 3)</span>
          <input className="input" type="number" min={3} max={15} step={0.5} value={espera} onChange={(e) => setEspera(Number(e.target.value))} />
        </label>
      </div>
      <div className="form-actions">
        {busy && <NoctisOrbitLoader size={30} label="Comprobando puerto" />}
        <button type="button" className="btn btn-primary" disabled={busy || !target.trim() || !(puerto >= 1 && puerto <= 65535)} onClick={() => void check()}>
          {busy ? "Comprobando…" : "Comprobar"}
        </button>
      </div>
      {error && <ErrorCard message={error} nextStep="El destino debe ser una IPv4 de la LAN y el puerto un número entre 1 y 65535." />}
      {history[0] && <p className="muted" style={{ marginTop: 10 }}>{history[0].interpretacion}</p>}
      {history.length > 0 && (
        <table className="noctis-table" style={{ marginTop: 8 }}>
          <thead>
            <tr>
              <th>Hora</th>
              <th>Destino</th>
              <th>Resultado</th>
              <th>Tiempo</th>
            </tr>
          </thead>
          <tbody>
            {history.map((h) => (
              <tr key={h.fecha + h.ip + h.puerto}>
                <td>{formatClock(h.fecha)}</td>
                <td className="mono">
                  {h.ip}:{h.puerto}
                </td>
                <td>
                  <StatusBadge {...STATE[h.estado]} />
                </td>
                <td className="num">{h.tiempoMs == null ? "—" : `${h.tiempoMs.toFixed(1)} ms`}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className="subtle" style={{ marginTop: 8 }}>
        Windows tarda unos 2 s en informar un rechazo (reintenta la conexión); por eso la espera mínima es de 3 s. El número de puerto no
        identifica el servicio: consúltalo en el equipo.
      </p>
    </article>
  );
}
