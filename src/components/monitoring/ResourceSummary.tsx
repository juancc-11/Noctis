import { useEffect, useState } from "react";
import StatusBadge from "../common/StatusBadge";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import Meter from "./Meter";
import { useNoctis } from "../../state/NoctisContext";
import { errorFor, isRunning, useMetrics } from "../../state/MetricsContext";
import { formatAge, formatBytes, formatPercent, isStale, ratio } from "../../state/format";
import { sessionBadge } from "../../state/status";
import type { DeviceMetrics, Disk } from "../../types/monitoring";

/** Unidad principal del sistema: "/" en Linux, "C:" en Windows; si no, la primera. */
function mainDisk(disks: Disk[] | undefined): Disk | undefined {
  return disks?.find((d) => d.ubicacion === "/" || d.ubicacion.toUpperCase() === "C:") ?? disks?.[0];
}

/** Fecha más antigua entre CPU, RAM y almacenamiento (la frescura del resumen la marca el dato más viejo). */
function oldest(m: DeviceMetrics | undefined): string | undefined {
  const dates = [m?.cpu?.fecha, m?.memoria?.fecha, m?.almacenamiento?.fecha].filter((d): d is string => Boolean(d));
  return dates.sort()[0];
}

/** Acción 2: últimos valores de CPU, RAM y almacenamiento por equipo. */
export default function ResourceSummary() {
  const { devices, connections, preferences } = useNoctis();
  const { metrics, running, errors, run } = useMetrics();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(t);
  }, []);

  const live = devices.filter((d) => connections[d.id]?.activa);
  const busy = live.some((d) => isRunning(running, d.id, "resumen"));

  function refreshAll() {
    live.forEach((d) => void run(d.id, "resumen", { muestreoMs: 1000, registrar: true }));
  }

  return (
    <article className="glass-card is-table span-12">
      <div className="card-title">
        <h2>
          Resumen de recursos
        </h2>
        <span className="input-row" style={{ flex: "none", alignItems: "center" }}>
          {busy && <NoctisOrbitLoader size={28} label="Consultando recursos" />}
          <button type="button" className="btn btn-sm btn-primary" disabled={live.length === 0 || busy} onClick={refreshAll}>
            {busy ? "Consultando…" : `Actualizar ${live.length} equipo(s)`}
          </button>
        </span>
      </div>
      {devices.length === 0 ? (
        <div className="empty-state">
          <strong>No hay equipos registrados</strong>
          <span>Regístralos y conéctate para ver sus recursos reales.</span>
        </div>
      ) : (
        <div className="table-scroll">
          <table className="noctis-table">
            <thead>
              <tr>
                <th>Equipo</th>
                <th>Sesión</th>
                <th style={{ width: "18%" }}>CPU</th>
                <th style={{ width: "20%" }}>RAM</th>
                <th style={{ width: "20%" }}>Almacenamiento</th>
                <th>Consulta</th>
              </tr>
            </thead>
            <tbody>
              {devices.map((d) => {
                const m = metrics[d.id];
                const disk = mainDisk(m?.almacenamiento?.valor);
                const fecha = oldest(m);
                const stale = fecha ? isStale(fecha, preferences.intervaloMonitoreoMs, now) : false;
                const error = errorFor(errors, d.id, "resumen");
                return (
                  <tr key={d.id}>
                    <td>
                      <strong>{d.nombre}</strong>
                      <div className="subtle mono">{d.direccion}</div>
                    </td>
                    <td>
                      <StatusBadge {...sessionBadge(connections[d.id])} />
                    </td>
                    <td>
                      {m?.cpu ? (
                        <>
                          <Meter compact value={m.cpu.valor.porcentaje} label={`CPU de ${d.nombre}`} />
                          <span className="subtle">{formatPercent(m.cpu.valor.porcentaje)}</span>
                        </>
                      ) : (
                        <span className="subtle">Sin datos</span>
                      )}
                    </td>
                    <td>
                      {m?.memoria ? (
                        <>
                          <Meter compact value={ratio(m.memoria.valor.usada, m.memoria.valor.total)} label={`RAM de ${d.nombre}`} />
                          <span className="subtle">
                            {formatBytes(m.memoria.valor.usada)} / {formatBytes(m.memoria.valor.total)}
                          </span>
                        </>
                      ) : (
                        <span className="subtle">Sin datos</span>
                      )}
                    </td>
                    <td>
                      {disk ? (
                        <>
                          <Meter compact value={ratio(disk.usado, disk.total)} label={`Almacenamiento ${disk.ubicacion} de ${d.nombre}`} />
                          <span className="subtle">
                            {disk.ubicacion}: {formatBytes(disk.libre)} libres
                          </span>
                        </>
                      ) : (
                        <span className="subtle">Sin datos</span>
                      )}
                    </td>
                    <td>
                      {error ? (
                        <StatusBadge text="Error en la consulta" tone="error" />
                      ) : fecha ? (
                        <>
                          <StatusBadge text={stale ? "Desactualizado" : "Actualizado"} tone={stale ? "warning" : "success"} />
                          <div className="subtle">{formatAge(fecha, now)}</div>
                        </>
                      ) : (
                        <StatusBadge text="Sin consultar" tone="neutral" />
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <p className="subtle" style={{ marginTop: 8 }}>
            Mismos datos que Monitoreo (una sola fuente). Se marca desactualizado tras 3 intervalos de monitoreo o 1 minuto.
          </p>
        </div>
      )}
    </article>
  );
}
