import { useState } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import MetricMeta from "../monitoring/MetricMeta";
import { api, errorText } from "../../services/api";
import { newOpId } from "../../state/format";
import type { NetworkResponse } from "../../types/network";

/** Máscara decimal a partir del prefijo IPv4 (24 → 255.255.255.0). */
function mask(prefix: number | null): string {
  if (prefix == null || prefix < 0 || prefix > 32) return "";
  const bits = prefix === 0 ? 0 : (0xffffffff << (32 - prefix)) >>> 0;
  return [24, 16, 8, 0].map((s) => (bits >>> s) & 255).join(".");
}

function stateTone(estado: string | null): { text: string; tone: "success" | "neutral" | "warning" } {
  const s = (estado ?? "").toLowerCase();
  if (s === "up") return { text: "Activa", tone: "success" };
  if (s === "down") return { text: "Desconectada", tone: "warning" };
  return { text: estado ? estado : "Sin dato", tone: "neutral" };
}

/** Acción 13: configuración de red de cada interfaz del equipo remoto. */
export default function NetworkConfigCard({ deviceId, disabledReason }: { deviceId: string; disabledReason: string | null }) {
  const [data, setData] = useState<NetworkResponse | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);

  async function query() {
    const opId = newOpId();
    setBusy(opId);
    setError(null);
    try {
      const res = await api.queryNetwork(deviceId, opId);
      if (res.resultado) setData(res.resultado);
      setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  const interfaces = (data?.config.interfaces ?? []).filter(
    (i) => showAll || ((i.ipv4.length > 0 || i.ipv6.length > 0) && (i.tipo ?? "").toLowerCase() !== "loopback" && i.nombre !== "lo"),
  );

  return (
    <article className="glass-card is-table span-12">
      <div className="card-title">
        <h2>
          Configuración de red
        </h2>
        <MetricMeta fecha={data?.fecha} />
      </div>
      <div className="card-toolbar">
        {disabledReason && <span className="hint">{disabledReason}</span>}
        {data && (
          <label className="toggle">
            <input type="checkbox" checked={showAll} onChange={(e) => setShowAll(e.target.checked)} />
            <span>Incluir interfaces sin dirección y de bucle local</span>
          </label>
        )}
        {busy ? (
          <>
            <NoctisOrbitLoader size={30} label="Consultando la red del equipo" />
            <button type="button" className="btn btn-sm btn-danger" onClick={() => void api.cancelOperation(busy)}>
              Cancelar
            </button>
          </>
        ) : (
          <button type="button" className="btn btn-sm" disabled={Boolean(disabledReason)} onClick={() => void query()}>
            Consultar
          </button>
        )}
      </div>
      {error && <ErrorCard message={error} nextStep="Comprueba la sesión con el equipo y vuelve a consultar." />}
      {data ? (
        <div className="table-scroll">
          <table className="noctis-table">
            <thead>
              <tr>
                <th>Interfaz</th>
                <th>Estado</th>
                <th>MAC</th>
                <th>IPv4 / prefijo (máscara)</th>
                <th>Puerta de enlace</th>
                <th>DNS</th>
              </tr>
            </thead>
            <tbody>
              {interfaces.map((i) => (
                <tr key={i.nombre}>
                  <td>
                    <strong>{i.nombre}</strong>
                    <div className="subtle">{[i.descripcion, i.tipo].filter(Boolean).join(" · ")}</div>
                    {i.ipv6.length > 0 && <div className="subtle mono" title={i.ipv6.map((e) => `${e.ip}/${e.prefijo}`).join("\n")}>IPv6: {i.ipv6.length} dirección(es)</div>}
                  </td>
                  <td>
                    <StatusBadge {...stateTone(i.estado)} />
                  </td>
                  <td className="mono">{i.mac ?? <span className="subtle">Sin valor</span>}</td>
                  <td className="mono">
                    {i.ipv4.length === 0 ? (
                      <span className="subtle">Sin valor</span>
                    ) : (
                      i.ipv4.map((e) => (
                        <div key={e.ip}>
                          {e.ip}/{e.prefijo ?? "?"} <span className="subtle">({mask(e.prefijo)})</span>
                        </div>
                      ))
                    )}
                  </td>
                  <td className="mono">{i.puertas.length ? i.puertas.join(", ") : <span className="subtle">Sin valor</span>}</td>
                  <td className="mono">
                    {(i.dns.length ? i.dns : data.config.dnsGlobal).join(", ") || <span className="subtle">Sin valor</span>}
                    {!i.dns.length && data.config.dnsGlobal.length > 0 && <div className="subtle">globales del sistema</div>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <details className="instructions">
            <summary>Instrucción ejecutada</summary>
            <pre className="code-block copyable" title="Clic para copiar">{data.instrucciones.join("\n\n")}</pre>
          </details>
        </div>
      ) : (
        <p className="subtle">Consulta el equipo para ver sus interfaces reales.</p>
      )}
    </article>
  );
}
