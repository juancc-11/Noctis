import { useMemo, useState } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import MetricMeta from "../monitoring/MetricMeta";
import { SERVICE_STATE } from "./serviceState";
import { api, errorText } from "../../services/api";
import { formatBytes, newOpId } from "../../state/format";
import type { ServicesResponse } from "../../types/network";

interface Props {
  deviceId: string;
  disabledReason: string | null;
  data: ServicesResponse | null;
  onData: (data: ServicesResponse) => void;
}

/** Acción 16: nombre y estado real de los servicios; "más usados" = mayor memoria de su proceso. */
export default function ServicesCard({ deviceId, disabledReason, data, onData }: Props) {
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<"top" | "todos">("top");
  const [filter, setFilter] = useState("");

  async function query() {
    const opId = newOpId();
    setBusy(opId);
    setError(null);
    try {
      const res = await api.listServices(deviceId, opId);
      if (res.resultado) onData(res.resultado);
      setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  const rows = useMemo(() => {
    const list = data?.servicios ?? [];
    if (view === "top") {
      return list.filter((s) => s.estado === "activo" && s.memoria != null).sort((a, b) => (b.memoria ?? 0) - (a.memoria ?? 0)).slice(0, 10);
    }
    const f = filter.trim().toLowerCase();
    return list.filter((s) => !f || s.nombre.toLowerCase().includes(f) || (s.descripcion ?? "").toLowerCase().includes(f));
  }, [data, view, filter]);
  const authorized = new Set((data?.autorizados ?? []).map((s) => s.toLowerCase().replace(/\.service$/, "")));

  return (
    <article className="glass-card is-table span-12">
      <div className="card-title">
        <h2>
          Servicios
        </h2>
        <MetricMeta fecha={data?.fecha} />
      </div>
      <div className="card-toolbar">
        {disabledReason && <span className="hint">{disabledReason}</span>}
        {busy ? (
          <>
            <NoctisOrbitLoader size={30} label="Consultando servicios" />
            <button type="button" className="btn btn-sm btn-danger" onClick={() => void api.cancelOperation(busy)}>
              Cancelar
            </button>
          </>
        ) : (
          <button type="button" className="btn btn-sm" disabled={Boolean(disabledReason)} onClick={() => void query()}>
            Consultar servicios
          </button>
        )}
      </div>
      {error && <ErrorCard message={error} nextStep="Comprueba la sesión con el equipo y vuelve a consultar." />}
      {data ? (
        <div className="stack">
          <div className="input-row" style={{ alignItems: "center" }}>
            <div className="segmented" role="tablist" aria-label="Vista de servicios">
              <button type="button" role="tab" aria-selected={view === "top"} className={view === "top" ? "active" : ""} onClick={() => setView("top")}>
                Los 10 más usados
              </button>
              <button type="button" role="tab" aria-selected={view === "todos"} className={view === "todos" ? "active" : ""} onClick={() => setView("todos")}>
                Todos ({data.servicios.length})
              </button>
            </div>
            {view === "todos" && <input className="input" placeholder="Buscar servicio por nombre o descripción" value={filter} onChange={(e) => setFilter(e.target.value)} />}
          </div>
          <div className="table-scroll">
            <table className="noctis-table">
              <thead>
                <tr>
                  <th>Servicio</th>
                  <th>Estado</th>
                  <th>Inicio</th>
                  <th>PID</th>
                  <th>Memoria</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((s) => (
                  <tr key={s.nombre}>
                    <td>
                      <strong className="mono">{s.nombre}</strong>
                      {authorized.has(s.nombre.toLowerCase()) && (
                        <span className="tag" style={{ marginLeft: 6 }}>
                          Práctica
                        </span>
                      )}
                      <div className="subtle">{s.descripcion}</div>
                    </td>
                    <td>
                      <StatusBadge {...SERVICE_STATE[s.estado]} />
                      <div className="subtle mono">{s.estadoOriginal}</div>
                    </td>
                    <td>{s.inicio ?? <span className="subtle">Sin dato</span>}</td>
                    <td className="mono">{s.pid ?? "—"}</td>
                    <td className="num">{s.memoria == null ? <span className="subtle">Sin dato</span> : formatBytes(s.memoria)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="subtle">
            Estado consultado en el equipo (systemctl / administrador de servicios de Windows); nunca se deduce por el número de puerto. «Más
            usados» = servicios activos con mayor memoria en su proceso. En Windows varios servicios comparten un proceso svchost, por lo que la
            memoria mostrada es la del proceso compartido.
          </p>
          <details className="instructions">
            <summary>Instrucción ejecutada</summary>
            <pre className="code-block copyable" title="Clic para copiar">{data.instrucciones.join("\n\n")}</pre>
          </details>
        </div>
      ) : (
        <p className="subtle">Consulta el equipo para ver el estado real de sus servicios.</p>
      )}
    </article>
  );
}
