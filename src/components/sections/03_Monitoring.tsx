import { useEffect, useRef, useState } from "react";
import SectionScaffold from "../common/SectionScaffold";
import StatusBadge from "../common/StatusBadge";
import { CpuCard, DeviceInfoCard, MemoryCard, ProcessesCard, StorageCard } from "../monitoring/MonitorCards";
import { useNoctis } from "../../state/NoctisContext";
import { isRunning, useMetrics } from "../../state/MetricsContext";
import { sessionBadge } from "../../state/status";
import type { MonitorKind } from "../../types/monitoring";

const SAMPLE_OPTIONS = [500, 1000, 2000, 5000];

export default function Monitoring() {
  const { devices, selectedDevice, selectDevice, connections, preferences } = useNoctis();
  const { run, running } = useMetrics();
  const [muestreoMs, setMuestreoMs] = useState(1000);
  const [auto, setAuto] = useState(false);
  const autoRef = useRef(auto);
  autoRef.current = auto;

  const deviceId = selectedDevice?.id;
  const conn = deviceId ? connections[deviceId] : undefined;
  const disabledReason = !selectedDevice
    ? "Selecciona un equipo."
    : !conn
      ? "Conéctate al equipo en Equipos y conexiones."
      : !conn.activa
        ? "La sesión se perdió: vuelve a conectar."
        : null;

  // Actualización automática real: CPU + RAM + almacenamiento cada intervalo configurado.
  // Si la consulta anterior sigue en curso, ese ciclo se omite (no se acumulan).
  useEffect(() => {
    if (!auto || !deviceId || disabledReason) return;
    void run(deviceId, "resumen", { muestreoMs, registrar: true });
    const timer = window.setInterval(() => {
      if (autoRef.current) void run(deviceId, "resumen", { muestreoMs, registrar: false });
    }, preferences.intervaloMonitoreoMs);
    return () => window.clearInterval(timer);
  }, [auto, deviceId, disabledReason, muestreoMs, preferences.intervaloMonitoreoMs, run]);

  // Al perder la sesión o cambiar de equipo, el modo automático se detiene.
  useEffect(() => {
    if (disabledReason) setAuto(false);
  }, [disabledReason]);

  function queryAll() {
    if (!deviceId) return;
    const kinds: MonitorKind[] = ["info", "cpu", "memoria", "almacenamiento", "procesos"];
    kinds.forEach((k) => void run(deviceId, k, { muestreoMs, registrar: true }));
  }

  const anyRunning = (["info", "cpu", "memoria", "almacenamiento", "procesos", "resumen"] as MonitorKind[]).some((k) => isRunning(running, deviceId, k));
  const cardProps = { deviceId: deviceId ?? "", muestreoMs, disabledReason };

  return (
    <SectionScaffold index={2} requirement={disabledReason ? "Sesión autenticada" : undefined}>
      <article className="glass-card span-12">
        <div className="monitor-toolbar">
          <label className="field">
            <span>Equipo</span>
            <select className="input" value={deviceId ?? ""} onChange={(e) => selectDevice(e.target.value || null)}>
              {devices.length === 0 && <option value="">Sin equipos registrados</option>}
              {devices.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.nombre} · {d.direccion} · {sessionBadge(connections[d.id]).text}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Intervalo de muestreo (CPU y procesos)</span>
            <select className="input" value={muestreoMs} onChange={(e) => setMuestreoMs(Number(e.target.value))}>
              {SAMPLE_OPTIONS.map((ms) => (
                <option key={ms} value={ms}>
                  {(ms / 1000).toLocaleString("es")} s
                </option>
              ))}
            </select>
          </label>
          <div className="monitor-actions">
            <StatusBadge {...sessionBadge(conn)} label="Sesión" />
            <label className="toggle">
              <input type="checkbox" checked={auto} disabled={Boolean(disabledReason)} onChange={(e) => setAuto(e.target.checked)} />
              <span>
                Automático cada {(preferences.intervaloMonitoreoMs / 1000).toLocaleString("es")} s
              </span>
            </label>
            <button type="button" className="btn btn-primary" disabled={Boolean(disabledReason) || anyRunning} onClick={queryAll}>
              {anyRunning ? "Consultando…" : "Consultar todo"}
            </button>
          </div>
        </div>
        {auto && (
          <p className="subtle" style={{ marginTop: 10 }}>
            Modo automático activo: CPU, RAM y almacenamiento se consultan en el equipo cada intervalo. Solo la primera consulta y los fallos quedan
            en el historial. El intervalo se cambia en Equipos y conexiones.
          </p>
        )}
      </article>

      {deviceId ? (
        <>
          <CpuCard {...cardProps} />
          <MemoryCard {...cardProps} />
          <DeviceInfoCard {...cardProps} className="span-12" />
          <StorageCard {...cardProps} />
          <ProcessesCard {...cardProps} />
        </>
      ) : (
        <article className="glass-card span-12">
          <div className="empty-state">
            <strong>No hay equipo seleccionado</strong>
            <span>Registra y conecta un equipo en Equipos y conexiones.</span>
          </div>
        </article>
      )}
    </SectionScaffold>
  );
}
