import { useState } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import { SERVICE_STATE } from "./serviceState";
import { api, errorText } from "../../services/api";
import { newOpId } from "../../state/format";
import type { Device } from "../../types/inventory";
import type { ServiceAction, ServiceActionReport } from "../../types/network";

const ACTIONS: { accion: ServiceAction; label: string; number: number }[] = [
  { accion: "iniciar", label: "Iniciar", number: 17 },
  { accion: "detener", label: "Detener", number: 18 },
  { accion: "reiniciar", label: "Reiniciar", number: 19 },
];

/** Instrucción que se enviará (la misma plantilla que usa el backend). */
function instruction(device: Device, servicio: string, accion: ServiceAction): string {
  if (device.sistema === "windows") {
    const cmdlet = { iniciar: "Start-Service", detener: "Stop-Service", reiniciar: "Restart-Service" }[accion];
    return `${cmdlet} -Name '${servicio}' -ErrorAction Stop`;
  }
  const verb = { iniciar: "start", detener: "stop", reiniciar: "restart" }[accion];
  return `sudo -n -- systemctl ${verb} -- ${servicio}\n# si sudo pide contraseña: sudo -S (enviada por la entrada estándar, nunca se registra)`;
}

/** Acciones 17, 18 y 19 sobre el servicio de práctica autorizado, con verificación del estado final. */
export default function ServiceControlCard({ device, disabledReason, onDone }: { device: Device; disabledReason: string | null; onDone: () => void }) {
  const [servicio, setServicio] = useState(device.serviciosAutorizados[0] ?? "");
  const [pending, setPending] = useState<ServiceAction | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [report, setReport] = useState<ServiceActionReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tiempo, setTiempo] = useState(0);

  const noServices = device.serviciosAutorizados.length === 0;
  const reason = disabledReason ?? (noServices ? "Autoriza un servicio de práctica en el inventario (Equipos y conexiones)." : null);

  async function execute(accion: ServiceAction) {
    setPending(null);
    const opId = newOpId();
    setBusy(opId);
    setError(null);
    setReport(null);
    try {
      const res = await api.controlService(device.id, servicio, accion, opId);
      setReport(res.resultado);
      setError(res.error);
      setTiempo(res.tiempo);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
      onDone();
    }
  }

  return (
    <article className="glass-card span-12">
      <div className="card-title">
        <h2>
          Controlar servicio de práctica
        </h2>
        <span className="hint">{device.nombre} · {device.direccion}</span>
      </div>
      <div className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }}>
        <label className="field" style={{ minWidth: 260 }}>
          <span>Servicio autorizado</span>
          <select className="input" value={servicio} onChange={(e) => setServicio(e.target.value)} disabled={noServices}>
            {noServices && <option value="">Sin servicios autorizados</option>}
            {device.serviciosAutorizados.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>
        </label>
        {ACTIONS.map((a) => (
          <button
            key={a.accion}
            type="button"
            className={a.accion === "detener" ? "btn btn-danger" : "btn"}
            disabled={Boolean(reason) || busy !== null || !servicio}
            onClick={() => setPending(a.accion)}
          >
            {a.label} <span className="subtle">({a.number})</span>
          </button>
        ))}
        {busy && (
          <>
            <NoctisOrbitLoader size={30} label="Ejecutando y verificando" />
            <button type="button" className="btn btn-sm btn-ghost" onClick={() => void api.cancelOperation(busy)}>
              Cancelar
            </button>
          </>
        )}
      </div>
      {reason && <p className="subtle" style={{ marginTop: 8 }}>{reason}</p>}

      {error && (
        <ErrorCard
          title={report ? "La acción no quedó verificada" : "No se pudo ejecutar"}
          message={error}
          nextStep="Revisa el estado final y la salida del equipo; un código de salida 0 no basta para dar la acción por buena."
        />
      )}
      {report && (
        <div className="stack" style={{ marginTop: 12 }}>
          <div className="input-row" style={{ alignItems: "center", flexWrap: "wrap" }}>
            <StatusBadge text={report.verificado ? "Verificado en el equipo" : "Sin verificar"} tone={report.verificado ? "success" : "error"} />
            <span>
              <strong className="mono">{report.servicio}</strong>:{" "}
              {report.antes ? <StatusBadge {...SERVICE_STATE[report.antes.estado]} /> : "?"} →{" "}
              {report.despues ? <StatusBadge {...SERVICE_STATE[report.despues.estado]} /> : "?"}
            </span>
            <span className="subtle">esperado: {SERVICE_STATE[report.esperado].text} · {tiempo} ms</span>
          </div>
          <dl className="kv">
            <dt>Código de salida</dt>
            <dd>{report.codigoSalida ?? "—"} (por sí solo no prueba el resultado)</dd>
            <dt>PID antes / después</dt>
            <dd className="mono">
              {report.antes?.pid ?? "—"} / {report.despues?.pid ?? "—"}
            </dd>
            <dt>Estados observados</dt>
            <dd>
              {report.transiciones.length === 0
                ? "—"
                : report.transiciones.map((t) => `${(t.ms / 1000).toFixed(1)} s: ${t.original}`).join(" → ")}
            </dd>
          </dl>
          {report.despues && report.despues.estado !== "activo" && (
            <p className="subtle">
              Recuerda: al terminar la práctica el servicio debe quedar <strong>activo</strong> y el puerto 18080 accesible (compruébalo en
              Red y diagnóstico → Comprobar un puerto).
            </p>
          )}
          {report.advertencias.length > 0 && (
            <ul className="warning-list">
              {report.advertencias.map((w) => (
                <li key={w}>{w}</li>
              ))}
            </ul>
          )}
          {report.salida && (
            <details className="instructions" open={!report.verificado}>
              <summary>Salida del equipo</summary>
              <pre className="code-block copyable" title="Clic para copiar">{report.salida}</pre>
            </details>
          )}
          <details className="instructions">
            <summary>Instrucciones ejecutadas ({report.instrucciones.length})</summary>
            <pre className="code-block copyable" title="Clic para copiar">{report.instrucciones.join("\n\n")}</pre>
          </details>
        </div>
      )}

      {pending && (
        <div className="dialog-backdrop" role="presentation" onKeyDown={(e) => e.key === "Escape" && setPending(null)}>
          <section className="glass-card confirm-dialog" role="dialog" aria-modal="true" aria-label="Confirmar acción sobre el servicio">
            <h2>
              {ACTIONS.find((a) => a.accion === pending)?.label} «{servicio}»
            </h2>
            <dl className="kv">
              <dt>Equipo</dt>
              <dd>
                {device.nombre} · <span className="mono">{device.direccion}</span> · {device.sistema === "windows" ? "Windows" : "Linux"}
              </dd>
              <dt>Servicio</dt>
              <dd className="mono">{servicio}</dd>
            </dl>
            <span className="subtle">Instrucción que se ejecutará:</span>
            <pre className="code-block copyable" title="Clic para copiar">{instruction(device, servicio, pending)}</pre>
            <p className="subtle">Después se volverá a consultar el estado del servicio para verificar el resultado.</p>
            <div className="dialog-actions">
              <button type="button" className="btn btn-ghost" onClick={() => setPending(null)} autoFocus>
                Cancelar
              </button>
              <button type="button" className={pending === "detener" ? "btn btn-danger" : "btn btn-primary"} onClick={() => void execute(pending)}>
                Confirmar y ejecutar
              </button>
            </div>
          </section>
        </div>
      )}
    </article>
  );
}
