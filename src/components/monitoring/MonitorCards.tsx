import { useMemo, useState, type ReactNode } from "react";
import ErrorCard from "../common/ErrorCard";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import Meter from "./Meter";
import MetricMeta from "./MetricMeta";
import CpuHistoryChart from "./CpuHistoryChart";
import { errorFor, isRunning, useMetrics } from "../../state/MetricsContext";
import { formatBytes, formatPercent, ratio } from "../../state/format";
import type { MonitorKind, ProcessEntry } from "../../types/monitoring";

interface CardProps {
  deviceId: string;
  muestreoMs: number;
  /** Sin sesión autenticada no hay consultas (botón deshabilitado con motivo). */
  disabledReason: string | null;
  className?: string;
}

function Shell({
  title,
  action,
  kind,
  fecha,
  props,
  children,
}: {
  title: string;
  action: string;
  kind: MonitorKind;
  fecha: string | undefined;
  props: CardProps;
  children: ReactNode;
}) {
  const { run, cancel, running, errors } = useMetrics();
  const busy = isRunning(running, props.deviceId, kind);
  const error = errorFor(errors, props.deviceId, kind);
  return (
    <article className={`glass-card ${props.className ?? "span-6"}`}>
      <div className="card-title">
        <h2>
          {title}
        </h2>
        <MetricMeta fecha={fecha} />
      </div>
      <div className="card-toolbar">
        {busy ? (
          <>
            <NoctisOrbitLoader size={30} label={`Consultando ${title}`} />
            <span className="subtle">Consultando el equipo…</span>
            <button type="button" className="btn btn-sm btn-danger" onClick={() => void cancel(props.deviceId, kind)}>
              Cancelar
            </button>
          </>
        ) : (
          <>
            {props.disabledReason && <span className="hint">{props.disabledReason}</span>}
            <button
              type="button"
              className="btn btn-sm"
              disabled={Boolean(props.disabledReason)}
              onClick={() => void run(props.deviceId, kind, { muestreoMs: props.muestreoMs, registrar: true })}
            >
              Consultar
            </button>
          </>
        )}
      </div>
      {error && !busy && <ErrorCard title="La consulta no se completó" message={error} nextStep="Comprueba la sesión con el equipo y vuelve a consultar." />}
      {children}
    </article>
  );
}

const na = (v: string | number | null | undefined) => (v == null || v === "" ? <span className="subtle">No disponible</span> : v);

/** Acción 8: información del equipo. */
export function DeviceInfoCard(props: CardProps) {
  const m = useMetrics().metrics[props.deviceId]?.info;
  const i = m?.valor;
  return (
    <Shell title="Información del equipo" action="8" kind="info" fecha={m?.fecha} props={props}>
      {i ? (
        <dl className="kv">
          <dt>Nombre</dt>
          <dd className="mono">{na(i.nombre)}</dd>
          <dt>Sistema</dt>
          <dd>{na(i.sistema)}</dd>
          <dt>Versión</dt>
          <dd>{na(i.version)}</dd>
          <dt>Arquitectura</dt>
          <dd>{na(i.arquitectura)}</dd>
          <dt>Procesador</dt>
          <dd>{na(i.procesador)}</dd>
          <dt>Núcleos lógicos</dt>
          <dd>{na(i.nucleos)}</dd>
          <dt>Memoria instalada</dt>
          <dd>{i.memoriaInstalada ? formatBytes(i.memoriaInstalada) : na(null)}</dd>
          <dt>Modelo</dt>
          <dd>{na(i.modelo)}</dd>
        </dl>
      ) : (
        <p className="subtle">Consulta el equipo para ver sus datos reales.</p>
      )}
    </Shell>
  );
}

/** Acción 9: uso de CPU con intervalo definido. */
export function CpuCard(props: CardProps) {
  const dm = useMetrics().metrics[props.deviceId];
  const c = dm?.cpu?.valor;
  return (
    <Shell title="Uso de CPU" action="9" kind="cpu" fecha={dm?.cpu?.fecha} props={{ ...props, className: props.className ?? "span-7" }}>
      {c ? (
        <div className="stack">
          <div className="metric-hero">
            <span className="metric-value">{formatPercent(c.porcentaje)}</span>
            <span className="subtle">
              medido en {(c.intervaloMs / 1000).toLocaleString("es", { maximumFractionDigits: 2 })} s · {c.nucleos ?? "?"} núcleos
            </span>
          </div>
          <Meter value={c.porcentaje} label="Uso de CPU" />
          <CpuHistoryChart points={dm?.cpuHistorial ?? []} />
          <dl className="kv">
            <dt>Carga media (1/5/15 min)</dt>
            <dd>{c.carga ? c.carga.map((v) => v.toFixed(2)).join(" · ") : <span className="subtle">No existe en Windows</span>}</dd>
          </dl>
          <details className="instructions">
            <summary>Qué representa esta lectura</summary>
            <p className="subtle" style={{ marginTop: 6 }}>
              Porcentaje del tiempo en que los núcleos no estuvieron inactivos durante el intervalo medido, promediado entre todos los núcleos
              (100 % = todos ocupados). {c.metodo}
            </p>
          </details>
        </div>
      ) : (
        <p className="subtle">Sin medición todavía.</p>
      )}
    </Shell>
  );
}

/** Acción 10: uso de RAM. */
export function MemoryCard(props: CardProps) {
  const m = useMetrics().metrics[props.deviceId]?.memoria;
  const r = m?.valor;
  return (
    <Shell title="Uso de RAM" action="10" kind="memoria" fecha={m?.fecha} props={{ ...props, className: props.className ?? "span-5" }}>
      {r ? (
        <div className="stack">
          <div className="metric-hero">
            <span className="metric-value">{formatBytes(r.usada)}</span>
            <span className="subtle">usada de {formatBytes(r.total)}</span>
          </div>
          <Meter value={ratio(r.usada, r.total)} label="RAM usada" />
          <dl className="kv">
            <dt>Total</dt>
            <dd>{formatBytes(r.total)}</dd>
            <dt>Usada</dt>
            <dd>{formatBytes(r.usada)}</dd>
            <dt>Disponible</dt>
            <dd>{formatBytes(r.disponible)}</dd>
            <dt>Libre (sin uso)</dt>
            <dd>{formatBytes(r.libre)}</dd>
            <dt>Swap / paginación</dt>
            <dd>{r.swapTotal ? `${formatBytes(r.swapUsada)} de ${formatBytes(r.swapTotal)}` : <span className="subtle">No configurada</span>}</dd>
          </dl>
          <p className="subtle">Disponible: {r.fuente} Usada = total − disponible.</p>
        </div>
      ) : (
        <p className="subtle">Sin medición todavía.</p>
      )}
    </Shell>
  );
}

/** Acción 11: almacenamiento. */
export function StorageCard(props: CardProps) {
  const m = useMetrics().metrics[props.deviceId]?.almacenamiento;
  return (
    <Shell title="Almacenamiento" action="11" kind="almacenamiento" fecha={m?.fecha} props={{ ...props, className: props.className ?? "span-12 is-table" }}>
      {m ? (
        <div className="table-scroll">
          <table className="noctis-table">
            <thead>
              <tr>
                <th>Ubicación</th>
                <th>Sistema de archivos</th>
                <th>Capacidad</th>
                <th>Usado</th>
                <th>Libre</th>
                <th style={{ width: "26%" }}>Ocupación</th>
              </tr>
            </thead>
            <tbody>
              {m.valor.map((d) => (
                <tr key={d.ubicacion}>
                  <td>
                    <strong className="mono">{d.ubicacion}</strong>
                    <div className="subtle">{[d.etiqueta, d.dispositivo].filter(Boolean).join(" · ")}</div>
                  </td>
                  <td>{d.tipo ?? "No disponible"}</td>
                  <td>{formatBytes(d.total)}</td>
                  <td>{formatBytes(d.usado)}</td>
                  <td>{formatBytes(d.libre)}</td>
                  <td>
                    <Meter value={ratio(d.usado, d.total)} label={`Ocupación de ${d.ubicacion}`} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="subtle">Sin medición todavía.</p>
      )}
    </Shell>
  );
}

type SortKey = "cpu" | "memoria" | "pid" | "nombre";

/** Acción 12: procesos. */
export function ProcessesCard(props: CardProps) {
  const m = useMetrics().metrics[props.deviceId]?.procesos;
  const [filter, setFilter] = useState("");
  const [sort, setSort] = useState<SortKey>("cpu");
  const [showAll, setShowAll] = useState(false);

  const rows = useMemo(() => {
    const list = m?.valor.procesos ?? [];
    const f = filter.trim().toLowerCase();
    const filtered = f ? list.filter((p) => p.nombre.toLowerCase().includes(f) || String(p.pid) === f || (p.usuario ?? "").toLowerCase().includes(f)) : list;
    const cmp: Record<SortKey, (a: ProcessEntry, b: ProcessEntry) => number> = {
      cpu: (a, b) => (b.cpu ?? -1) - (a.cpu ?? -1),
      memoria: (a, b) => (b.memoria ?? -1) - (a.memoria ?? -1),
      pid: (a, b) => a.pid - b.pid,
      nombre: (a, b) => a.nombre.localeCompare(b.nombre),
    };
    return [...filtered].sort(cmp[sort]);
  }, [m, filter, sort]);
  const visible = showAll ? rows : rows.slice(0, 40);

  return (
    <Shell title="Procesos" action="12" kind="procesos" fecha={m?.fecha} props={{ ...props, className: props.className ?? "span-12 is-table" }}>
      {m ? (
        <div className="stack">
          <div className="input-row">
            <input className="input" placeholder="Filtrar por nombre, PID o usuario" value={filter} onChange={(e) => setFilter(e.target.value)} />
            <select className="input" style={{ flex: "0 0 220px" }} value={sort} onChange={(e) => setSort(e.target.value as SortKey)} aria-label="Ordenar procesos">
              <option value="cpu">Ordenar por CPU</option>
              <option value="memoria">Ordenar por memoria</option>
              <option value="pid">Ordenar por PID</option>
              <option value="nombre">Ordenar por nombre</option>
            </select>
          </div>
          <div className="table-scroll">
            <table className="noctis-table">
              <thead>
                <tr>
                  <th>PID</th>
                  <th>Nombre</th>
                  <th>Usuario</th>
                  <th>CPU</th>
                  <th>Memoria</th>
                </tr>
              </thead>
              <tbody>
                {visible.map((p) => (
                  <tr key={p.pid}>
                    <td className="mono">{p.pid}</td>
                    <td>{p.nombre}</td>
                    <td>{p.usuario ?? <span className="subtle">No disponible</span>}</td>
                    <td className="num">{p.cpu == null ? <span className="subtle" title="Windows negó el acceso o el proceso inició durante la medición">Requiere permisos / sin muestra</span> : formatPercent(p.cpu, 2)}</td>
                    <td className="num">{formatBytes(p.memoria)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="form-actions">
            <span className="hint">
              {rows.length} de {m.valor.procesos.length} procesos · intervalo medido {(m.valor.intervaloMs / 1000).toFixed(2)} s
            </span>
            {rows.length > 40 && (
              <button type="button" className="btn btn-sm" onClick={() => setShowAll((v) => !v)}>
                {showAll ? "Mostrar 40" : `Mostrar los ${rows.length}`}
              </button>
            )}
          </div>
          <p className="subtle">{m.valor.nota}</p>
        </div>
      ) : (
        <p className="subtle">Sin medición todavía.</p>
      )}
    </Shell>
  );
}
