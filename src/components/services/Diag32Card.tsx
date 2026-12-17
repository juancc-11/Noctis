import { useEffect, useMemo, useState } from "react";
import StatusBadge, { type StatusTone } from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import ConfirmDialog from "../common/ConfirmDialog";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import { api, errorText } from "../../services/api";
import { listenNoctis } from "../../services/noctisClient";
import { newOpId } from "../../state/format";
import { useNoctis } from "../../state/NoctisContext";
import type { PortState } from "../../types/network";
import {
  PORT_SCAN_EVENT,
  type ClosureState,
  type DiagCase,
  type DiagOption,
  type DiagPreview,
  type DiagStep,
  type Listener,
  type PortScanStep,
} from "../../types/diag32";

const PORT_TONE: Record<PortState, { text: string; tone: StatusTone }> = {
  aceptada: { text: "Aceptada", tone: "success" },
  rechazada: { text: "Rechazada", tone: "neutral" },
  sin_respuesta: { text: "Sin respuesta", tone: "warning" },
  inalcanzable: { text: "Inalcanzable", tone: "error" },
};

const CLOSURE_TONE: Record<ClosureState, { text: string; tone: StatusTone }> = {
  cerrado: { text: "Cierre verificado", tone: "success" },
  abierto: { text: "Sigue abierto", tone: "error" },
  reaparecio: { text: "Reapareció: la falla continúa", tone: "error" },
  indeterminado: { text: "Indeterminado", tone: "warning" },
};

type MenuKey = 1 | 2 | 3 | 4 | 5;
const MENU: { key: MenuKey; label: string; hint: string }[] = [
  { key: 1, label: "1 · Puertos en escucha", hint: "Qué proceso escucha en cada puerto del equipo." },
  { key: 2, label: "2 · Proceso / servicio", hint: "Relaciona un PID con su servicio, o consulta un servicio y su política de reinicio." },
  { key: 3, label: "3 · Detener servicio", hint: "Detiene un servicio y verifica el estado final (requiere justificación)." },
  { key: 4, label: "4 · Terminar proceso", hint: "Termina un PID que escucha en el rango (requiere justificación; nunca el del puerto administrativo)." },
  { key: 5, label: "5 · Restaurar servicio", hint: "Inicia de nuevo el servicio y verifica que quede activo." },
];

function defaultDeviceId(devices: { id: string; nombre: string }[], fallback: string | null): string {
  return devices.find((d) => d.nombre.toLowerCase() === "raspi03")?.id ?? fallback ?? devices[0]?.id ?? "";
}

function StepView({ step }: { step: DiagStep }) {
  const tone: StatusTone = step.error ? "error" : step.verificado ? "success" : "warning";
  return (
    <details className="instructions diag-step" open={step.opcion !== 1 || Boolean(step.error)}>
      <summary>
        <span className="mono">#{step.numero}</span> Opción {step.opcion}: {step.titulo}
        {step.parametros && <span className="mono subtle"> · {step.parametros}</span>}{" "}
        <StatusBadge text={step.error ? "Falló" : step.verificado ? "Verificado" : "Sin verificar"} tone={tone} />
      </summary>
      <div className="stack" style={{ marginTop: 8 }}>
        {step.justificacion && (
          <p className="diag-justification">
            <strong>Justificación:</strong> {step.justificacion}
          </p>
        )}
        <div>
          <span className="subtle">Instrucción real ejecutada:</span>
          <pre className="code-block copyable" title="Clic para copiar">{step.instrucciones.join("\n\n")}</pre>
        </div>
        <div>
          <span className="subtle">Salida del equipo (código {step.codigoSalida ?? "—"}, {step.tiempoMs} ms):</span>
          <pre className="code-block copyable" title="Clic para copiar">{step.salida || "(sin salida)"}</pre>
        </div>
        {step.hallazgos.length > 0 && (
          <ul className="diag-findings">
            {step.hallazgos.map((h, i) => (
              <li key={i}>{h}</li>
            ))}
          </ul>
        )}
        {step.error && <p className="error-text">{step.error}</p>}
      </div>
    </details>
  );
}

function ListenerTable({ listeners, onPid }: { listeners: Listener[]; onPid: (pid: number) => void }) {
  const rows = listeners.filter((l) => l.enRango || l.administrativo);
  if (rows.length === 0) return <p className="subtle">Ningún proceso escucha en el rango ni en el puerto administrativo.</p>;
  return (
    <table className="noctis-table">
      <thead>
        <tr>
          <th>Puerto</th>
          <th>Dirección</th>
          <th>PID</th>
          <th>Proceso</th>
          <th>Clasificación</th>
          <th />
        </tr>
      </thead>
      <tbody>
        {rows.map((l) => (
          <tr key={`${l.direccion}:${l.puerto}:${l.pid}`}>
            <td className="mono">{l.puerto}</td>
            <td className="mono">{l.direccion}</td>
            <td className="mono">{l.pid ?? "?"}</td>
            <td>{l.proceso ?? "desconocido"}</td>
            <td>
              {l.administrativo ? <StatusBadge text="Puerto administrativo (protegido)" tone="info" /> : <StatusBadge text="En el rango" tone="warning" />}
            </td>
            <td>
              {l.pid !== null && !l.administrativo && (
                <button type="button" className="btn btn-sm btn-ghost" onClick={() => onPid(l.pid!)}>
                  Usar PID
                </button>
              )}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** Acción 32: secuencia guiada de diagnóstico, corrección verificada y restauración. */
export default function Diag32Card() {
  const { devices, connections, student, selectedDevice, refreshPending } = useNoctis();
  const [diag, setDiag] = useState<DiagCase | null>(null);
  const [deviceId, setDeviceId] = useState(() => defaultDeviceId(devices, selectedDevice?.id ?? null));
  const [desde, setDesde] = useState("8000");
  const [hasta, setHasta] = useState("8100");
  const [scan, setScan] = useState<PortScanStep | null>(null);
  const [busy, setBusy] = useState<{ opId: string; label: string } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const [menu, setMenu] = useState<MenuKey>(1);
  const [byPid, setByPid] = useState(true);
  const [pid, setPid] = useState("");
  const [nombre, setNombre] = useState("");
  const [preview, setPreview] = useState<{ option: DiagOption; data: DiagPreview } | null>(null);
  const [justificacion, setJustificacion] = useState("");

  const [puertoCierre, setPuertoCierre] = useState("");
  const [servicioRest, setServicioRest] = useState("");
  const [puertoRest, setPuertoRest] = useState("");
  const [confirmReset, setConfirmReset] = useState(false);

  useEffect(() => {
    api.diagGet().then(setDiag).catch(() => undefined);
  }, []);

  useEffect(() => {
    if (!deviceId && devices.length > 0) setDeviceId(defaultDeviceId(devices, selectedDevice?.id ?? null));
  }, [devices, deviceId, selectedDevice]);

  const device = devices.find((d) => d.id === deviceId) ?? null;
  const conn = device ? connections[device.id] : undefined;
  const lastListeners = useMemo(() => [...(diag?.pasos ?? [])].reverse().find((p) => p.oyentes)?.oyentes ?? null, [diag]);
  const openInitial = useMemo(() => diag?.exploracionInicial.filter((c) => c.estado === "aceptada").map((c) => c.puerto) ?? [], [diag]);
  const caseConn = diag ? connections[diag.deviceId] : undefined;

  const startReason = !student
    ? "Crea tu perfil en Equipos y conexiones."
    : !device
      ? "Elige el equipo a diagnosticar."
      : !conn?.activa
        ? `Conéctate a ${device.nombre} en Equipos y conexiones.`
        : null;
  const caseReason = !diag ? "Registra el caso y explora el rango (paso 1)." : !caseConn?.activa ? `La sesión con ${diag.equipo} no está activa: vuelve a conectar.` : null;

  async function run<T>(label: string, fn: (opId: string) => Promise<T>): Promise<T | null> {
    const opId = newOpId();
    setBusy({ opId, label });
    setError(null);
    try {
      return await fn(opId);
    } catch (caught) {
      setError(errorText(caught));
      return null;
    } finally {
      setBusy(null);
      void refreshPending();
    }
  }

  async function refreshCase() {
    setDiag(await api.diagGet());
  }

  async function startScan() {
    const a = Number(desde);
    const b = Number(hasta);
    if (!Number.isInteger(a) || !Number.isInteger(b) || a < 1 || b > 65535 || a > b) {
      setError("Rango no válido: escribe dos números entre 1 y 65535 con «desde» ≤ «hasta».");
      return;
    }
    setScan({ completados: 0, total: b - a + 1, percent: 0, abiertos: [] });
    const unlisten = await listenNoctis<PortScanStep>(PORT_SCAN_EVENT, ({ payload }) => setScan(payload));
    try {
      const res = await run("Explorando el rango", (opId) => api.diagStart(deviceId, a, b, opId));
      if (res) {
        if (res.resultado) setDiag(res.resultado);
        if (res.error) setError(res.error);
      }
    } finally {
      unlisten();
    }
  }

  function buildOption(): DiagOption | string {
    const pidNum = Number(pid);
    const needPid = menu === 4 || (menu === 2 && byPid);
    if (needPid && (!Number.isInteger(pidNum) || pidNum < 2)) return "Escribe un PID válido (número entero mayor que 1).";
    if (!needPid && menu !== 1 && !nombre.trim()) return "Escribe el nombre del servicio.";
    switch (menu) {
      case 1:
        return { opcion: "puertos" };
      case 2:
        return byPid ? { opcion: "proceso_pid", pid: pidNum } : { opcion: "servicio_nombre", nombre: nombre.trim() };
      case 3:
        return { opcion: "detener_servicio", nombre: nombre.trim() };
      case 4:
        return { opcion: "terminar_proceso", pid: pidNum };
      case 5:
        return { opcion: "restaurar_servicio", nombre: nombre.trim() };
    }
  }

  async function openPreview() {
    const option = buildOption();
    if (typeof option === "string") {
      setError(option);
      return;
    }
    setError(null);
    try {
      const res = await api.diagPreview(option);
      if (res.resultado) {
        setJustificacion("");
        setPreview({ option, data: res.resultado });
      } else setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    }
  }

  async function executePreview() {
    if (!preview) return;
    const { option, data } = preview;
    setPreview(null);
    const res = await run(data.titulo, (opId) => api.diagRun(option, data.requiereJustificacion ? justificacion : null, opId));
    if (res?.error) setError(res.error);
    await refreshCase();
    // Tras detener o restaurar, se propone el mismo servicio para la verificación final.
    if (option.opcion === "detener_servicio" || option.opcion === "restaurar_servicio") setServicioRest(option.nombre);
  }

  async function verifyClosure() {
    const port = Number(puertoCierre);
    const res = await run("Verificando el cierre", (opId) => api.diagVerifyClosure(port, opId));
    if (res?.error) setError(res.error);
    await refreshCase();
  }

  async function saveEvidence() {
    const res = await run("Guardando la evidencia", () => api.diagSaveEvidence());
    if (res?.error) setError(res.error);
    await refreshCase();
  }

  async function verifyRestore() {
    const res = await run("Verificando la restauración", (opId) => api.diagVerifyRestore(servicioRest.trim(), Number(puertoRest), opId));
    if (res && !res.resultado && res.error) setError(res.error);
    // El resultado de la restauración (listo o pendiente) también queda en Evidencias.
    if (res?.resultado) {
      const saved = await run("Guardando el resultado de la restauración", () => api.diagSaveEvidence());
      if (saved?.error) setError(saved.error);
    }
    await refreshCase();
  }

  async function resetCase() {
    setConfirmReset(false);
    await api.diagReset();
    setDiag(null);
    setScan(null);
    setError(null);
  }

  const stepStatus: { label: string; done: boolean; tone: StatusTone; text: string }[] = [
    { label: "Registro y exploración", done: Boolean(diag), tone: diag ? (diag.exploracionCancelada ? "warning" : "success") : "neutral", text: diag ? (diag.exploracionCancelada ? "Incompleta" : "Hecha") : "Pendiente" },
    { label: "Menú de instrucciones", done: (diag?.pasos.length ?? 0) > 0, tone: (diag?.pasos.length ?? 0) > 0 ? "success" : "neutral", text: `${diag?.pasos.length ?? 0} pasos` },
    {
      label: "Corrección justificada",
      done: Boolean(diag?.pasos.some((p) => p.justificacion)),
      tone: diag?.pasos.some((p) => p.justificacion && p.verificado) ? "success" : diag?.pasos.some((p) => p.justificacion) ? "warning" : "neutral",
      text: diag?.pasos.some((p) => p.justificacion && p.verificado) ? "Aplicada" : diag?.pasos.some((p) => p.justificacion) ? "Sin verificar" : "Pendiente",
    },
    { label: "Cierre verificado", done: diag?.cierre?.estado === "cerrado", tone: diag?.cierre ? CLOSURE_TONE[diag.cierre.estado].tone : "neutral", text: diag?.cierre ? CLOSURE_TONE[diag.cierre.estado].text : "Pendiente" },
    { label: "Evidencia guardada", done: diag?.evidencia?.estado === "verificada", tone: diag?.evidencia ? (diag.evidencia.estado === "verificada" ? "success" : "warning") : "neutral", text: diag?.evidencia ? (diag.evidencia.estado === "verificada" ? "Verificada" : "Pendiente") : "Pendiente" },
    { label: "Restauración", done: Boolean(diag?.restauracion?.listo), tone: diag?.restauracion ? (diag.restauracion.listo ? "success" : "error") : "neutral", text: diag?.restauracion ? (diag.restauracion.listo ? "Lista" : "Pendiente") : "Pendiente" },
  ];

  const disabled = Boolean(caseReason) || busy !== null;

  return (
    <article className="glass-card span-12 diag32">
      <div className="card-title">
        <h2>
          Diagnóstico y restauración guiada
        </h2>
        {diag && (
          <button type="button" className="btn btn-sm btn-ghost" disabled={busy !== null} onClick={() => setConfirmReset(true)}>
            Nuevo caso
          </button>
        )}
      </div>

      <ol className="diag-stepper" aria-label="Avance del diagnóstico">
        {stepStatus.map((s, i) => (
          <li key={s.label} className={s.done ? "is-done" : ""}>
            <span className="diag-stepper-index">{i + 1}</span>
            <span className="diag-stepper-label">{s.label}</span>
            <StatusBadge text={s.text} tone={s.tone} />
          </li>
        ))}
      </ol>

      {error && <ErrorCard title="No se completó la operación" message={error} nextStep="Revisa el mensaje y la salida del equipo antes de repetir." />}
      {busy && (
        <div className="input-row" style={{ alignItems: "center", marginTop: 10 }}>
          <NoctisOrbitLoader size={30} label={busy.label} />
          <span className="subtle">{busy.label}…</span>
          <button type="button" className="btn btn-sm btn-ghost" onClick={() => void api.cancelOperation(busy.opId)}>
            Cancelar
          </button>
        </div>
      )}

      {/* ---------------- Paso 1 ---------------- */}
      <section className="diag-block">
        <h3>1 · Explorar el rango de puertos</h3>
        {diag ? (
          <div className="stack">
            <dl className="kv">
              <dt>Operador / sesión</dt>
              <dd className="mono">
                {diag.estudiante} · {diag.sesion}
              </dd>
              <dt>Equipo</dt>
              <dd>
                {diag.equipo} · <span className="mono">{diag.ip}</span> · {diag.sistema === "windows" ? "Windows" : "Linux"}
              </dd>
              <dt>Rango TCP</dt>
              <dd className="mono">
                {diag.desde}–{diag.hasta} (puerto administrativo {diag.puertoAdministrativo} excluido)
              </dd>
              <dt>Estado inicial</dt>
              <dd>
                {openInitial.length === 0 ? (
                  <StatusBadge text="Ningún puerto aceptó la conexión" tone="neutral" />
                ) : (
                  <span className="chips">
                    {openInitial.map((p) => (
                      <span key={p} className="chip chip-warn">
                        {p} aceptada
                      </span>
                    ))}
                  </span>
                )}
                <span className="subtle">
                  {" "}
                  · {(["rechazada", "sin_respuesta", "inalcanzable"] as PortState[]).map((s) => `${diag.exploracionInicial.filter((c) => c.estado === s).length} ${PORT_TONE[s].text.toLowerCase()}`).join(" · ")}
                </span>
              </dd>
            </dl>
            {diag.exploracionCancelada && <p className="warning-list">La exploración se canceló: el estado inicial está incompleto.</p>}
          </div>
        ) : (
          <div className="stack">
            <div className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }}>
              <label className="field" style={{ minWidth: 240 }}>
                <span>Equipo a diagnosticar</span>
                <select className="input" value={deviceId} onChange={(e) => setDeviceId(e.target.value)}>
                  {devices.length === 0 && <option value="">Sin equipos registrados</option>}
                  {devices.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.nombre} · {d.direccion} · {connections[d.id]?.activa ? "sesión activa" : "sin sesión"}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field" style={{ width: 110 }}>
                <span>Desde</span>
                <input className="input mono" inputMode="numeric" value={desde} onChange={(e) => setDesde(e.target.value.replace(/\D/g, ""))} />
              </label>
              <label className="field" style={{ width: 110 }}>
                <span>Hasta</span>
                <input className="input mono" inputMode="numeric" value={hasta} onChange={(e) => setHasta(e.target.value.replace(/\D/g, ""))} />
              </label>
              <button type="button" className="btn btn-primary" disabled={Boolean(startReason) || busy !== null} onClick={() => void startScan()}>
                Registrar y explorar
              </button>
            </div>
            <p className="subtle">
              {startReason ??
                `Rango de puertos a revisar. Se explora desde este computador; el puerto de administración de ${device?.nombre} (${device?.puertoSsh}) nunca se toca.`}
            </p>
          </div>
        )}
        {scan && busy?.label === "Explorando el rango" && (
          <NoctisLoadingBar
            mode="determinate"
            percent={scan.percent}
            phaseLabel="Exploración TCP del rango"
            metricsSummary={`${scan.completados} / ${scan.total} puertos · abiertos: ${scan.abiertos.length ? scan.abiertos.join(", ") : "ninguno"}`}
            status="running"
            onCancel={() => busy && void api.cancelOperation(busy.opId)}
          />
        )}
      </section>

      {/* ---------------- Pasos 2 y 3 ---------------- */}
      <section className="diag-block">
        <h3>2 · Investigar y corregir</h3>
        <div className="segmented diag-menu" role="tablist">
          {MENU.map((m) => (
            <button key={m.key} type="button" role="tab" aria-selected={menu === m.key} className={menu === m.key ? "active" : ""} onClick={() => setMenu(m.key)}>
              {m.label}
            </button>
          ))}
        </div>
        <p className="subtle">{MENU.find((m) => m.key === menu)?.hint}</p>
        <div className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }}>
          {menu === 2 && (
            <div className="segmented">
              <button type="button" className={byPid ? "active" : ""} onClick={() => setByPid(true)}>
                Por PID
              </button>
              <button type="button" className={!byPid ? "active" : ""} onClick={() => setByPid(false)}>
                Por nombre
              </button>
            </div>
          )}
          {(menu === 4 || (menu === 2 && byPid)) && (
            <label className="field" style={{ width: 140 }}>
              <span>PID</span>
              <input className="input mono" inputMode="numeric" value={pid} onChange={(e) => setPid(e.target.value.replace(/\D/g, ""))} />
            </label>
          )}
          {(menu === 3 || menu === 5 || (menu === 2 && !byPid)) && (
            <label className="field" style={{ minWidth: 240 }}>
              <span>Servicio</span>
              <input className="input mono" list="diag-services" value={nombre} onChange={(e) => setNombre(e.target.value)} placeholder="p. ej. falla-lab.service" />
              <datalist id="diag-services">
                {[...(diag?.serviciosObservados ?? []), ...(devices.find((d) => d.id === diag?.deviceId)?.serviciosAutorizados ?? [])].map((s) => (
                  <option key={s} value={s} />
                ))}
              </datalist>
            </label>
          )}
          <button type="button" className={menu === 3 || menu === 4 ? "btn btn-danger" : "btn"} disabled={disabled} onClick={() => void openPreview()}>
            Ver instrucción
          </button>
        </div>
        {caseReason && <p className="subtle">{caseReason}</p>}
        {diag && diag.serviciosObservados.length > 0 && (
          <p className="subtle">
            Servicios relacionados con un puerto del rango: <span className="mono">{diag.serviciosObservados.join(", ")}</span>
          </p>
        )}
        {lastListeners && (
          <div className="glass-card is-table" style={{ marginTop: 10 }}>
            <ListenerTable
              listeners={lastListeners}
              onPid={(p) => {
                setPid(String(p));
                if (menu !== 2 && menu !== 4) setMenu(2);
                setByPid(true);
              }}
            />
          </div>
        )}
        {diag && diag.pasos.length > 0 && (
          <div className="stack" style={{ marginTop: 12 }}>
            {[...diag.pasos].reverse().map((s) => (
              <StepView key={s.numero} step={s} />
            ))}
          </div>
        )}
      </section>

      {/* ---------------- Paso 4 ---------------- */}
      <section className="diag-block">
        <h3>3 · Verificar el cierre del puerto</h3>
        <p className="subtle">Se repite la exploración de todo el rango y la consulta remota. Cerrado solo si el equipo rechaza la conexión y ningún proceso escucha, dos veces separadas por 5 s. Un tiempo de espera agotado no cuenta como cierre.</p>
        <div className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }}>
          <label className="field" style={{ width: 160 }}>
            <span>Puerto</span>
            <input className="input mono" list="diag-open-ports" inputMode="numeric" value={puertoCierre} onChange={(e) => setPuertoCierre(e.target.value.replace(/\D/g, ""))} />
            <datalist id="diag-open-ports">
              {openInitial.map((p) => (
                <option key={p} value={p} />
              ))}
            </datalist>
          </label>
          <button type="button" className="btn" disabled={disabled || !puertoCierre} onClick={() => void verifyClosure()}>
            Verificar cierre
          </button>
        </div>
        {diag?.cierre && (
          <div className="stack" style={{ marginTop: 10 }}>
            <div className="input-row" style={{ alignItems: "center", flexWrap: "wrap" }}>
              <StatusBadge label={`Puerto ${diag.cierre.puerto}`} {...CLOSURE_TONE[diag.cierre.estado]} />
              <span>{diag.cierre.interpretacion}</span>
            </div>
            <dl className="kv">
              <dt>Exploración repetida</dt>
              <dd>
                {diag.cierre.reexploracionTotal} puertos ·{" "}
                {diag.cierre.reexploracionAbiertos.length === 0 ? (
                  <StatusBadge text="Ningún puerto del rango acepta conexiones" tone="success" />
                ) : (
                  <StatusBadge text={`Aceptan: ${diag.cierre.reexploracionAbiertos.join(", ")}`} tone="warning" />
                )}
              </dd>
              <dt>1.ª comprobación</dt>
              <dd>
                TCP <StatusBadge {...PORT_TONE[diag.cierre.primera.sonda]} /> · {diag.cierre.primera.oyentes.length} proceso(s) en escucha
              </dd>
              {diag.cierre.segunda && (
                <>
                  <dt>2.ª comprobación</dt>
                  <dd>
                    TCP <StatusBadge {...PORT_TONE[diag.cierre.segunda.sonda]} /> · {diag.cierre.segunda.oyentes.length} proceso(s) en escucha
                  </dd>
                </>
              )}
            </dl>
            <details className="instructions">
              <summary>Instrucciones de verificación</summary>
              <pre className="code-block copyable" title="Clic para copiar">{diag.cierre.instrucciones.join("\n\n")}</pre>
            </details>
          </div>
        )}
      </section>

      {/* ---------------- Paso 5 ---------------- */}
      <section className="diag-block">
        <h3>4 · Guardar el registro de la corrección</h3>
        <p className="subtle">Guarda en la carpeta «Evidencias» del equipo lo que hiciste: instrucciones, resultados, motivos y comprobaciones (verificado con SHA-256), con una copia en este computador.</p>
        <button type="button" className="btn" disabled={disabled || !diag?.pasos.length} onClick={() => void saveEvidence()}>
          Guardar registro
        </button>
        {diag?.evidencia && (
          <dl className="kv" style={{ marginTop: 10 }}>
            <dt>Estado</dt>
            <dd>
              <StatusBadge text={diag.evidencia.estado === "verificada" ? "Copia en el equipo verificada" : "Copia en el equipo pendiente"} tone={diag.evidencia.estado === "verificada" ? "success" : "warning"} />
            </dd>
            <dt>Archivo</dt>
            <dd className="mono">{diag.evidencia.nombre}</dd>
            <dt>En el equipo</dt>
            <dd className="mono copyable">{diag.evidencia.remota ?? "—"}</dd>
            <dt>Copia local</dt>
            <dd className="mono copyable">{diag.evidencia.local ?? "— (elige la carpeta local de trabajo)"}</dd>
            <dt>SHA-256</dt>
            <dd className="mono copyable">{diag.evidencia.sha256}</dd>
            {diag.evidencia.detalle && (
              <>
                <dt>Detalle</dt>
                <dd>{diag.evidencia.detalle}</dd>
              </>
            )}
          </dl>
        )}
      </section>

      {/* ---------------- Paso 6 ---------------- */}
      <section className="diag-block">
        <h3>5 · Restaurar y verificar el equipo</h3>
        <p className="subtle">Primero guarda el registro (paso 4). Después restaura el servicio con la opción 5 y verifica que todo quedó bien: servicio activo, puerto accesible y acceso de administración.</p>
        <div className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }}>
          <label className="field" style={{ minWidth: 240 }}>
            <span>Servicio restaurado</span>
            <input className="input mono" list="diag-services" value={servicioRest} onChange={(e) => setServicioRest(e.target.value)} />
          </label>
          <label className="field" style={{ width: 140 }}>
            <span>Puerto del servicio</span>
            <input className="input mono" list="diag-open-ports" inputMode="numeric" value={puertoRest} onChange={(e) => setPuertoRest(e.target.value.replace(/\D/g, ""))} />
          </label>
          <button type="button" className="btn btn-primary" disabled={disabled || !servicioRest.trim() || !puertoRest} onClick={() => void verifyRestore()}>
            Verificar restauración
          </button>
        </div>
        {diag?.restauracion && (
          <div className="stack" style={{ marginTop: 10 }}>
            <ul className="diag-checks">
              {diag.restauracion.comprobaciones.map((c) => (
                <li key={c.nombre}>
                  <StatusBadge text={c.correcto ? "Correcto" : "Falla"} tone={c.correcto ? "success" : "error"} /> <strong>{c.nombre}:</strong> {c.detalle}
                </li>
              ))}
            </ul>
            <div className={`diag-verdict ${diag.restauracion.listo ? "is-ready" : "is-pending"}`} role="status">
              <StatusBadge text={diag.restauracion.listo ? "Listo" : "Pendiente"} tone={diag.restauracion.listo ? "success" : "error"} />
              <strong>{diag.restauracion.mensaje}</strong>
            </div>
          </div>
        )}
      </section>

      {preview && (
        <div className="dialog-backdrop" role="presentation" onKeyDown={(e) => e.key === "Escape" && setPreview(null)}>
          <section className="glass-card confirm-dialog" role="dialog" aria-modal="true" aria-label="Confirmar instrucción">
            <h2>
              Opción {preview.data.opcion}: {preview.data.titulo}
            </h2>
            <dl className="kv">
              <dt>Equipo</dt>
              <dd>
                {diag?.equipo} · <span className="mono">{diag?.ip}</span>
              </dd>
            </dl>
            <span className="subtle">Instrucción real que se ejecutará:</span>
            <pre className="code-block copyable" title="Clic para copiar">{preview.data.instrucciones.join("\n\n")}</pre>
            {preview.data.requiereJustificacion && (
              <label className="field">
                <span>Motivo (obligatorio): ¿qué observaste que te lleva a esta corrección?</span>
                <textarea className="input" rows={3} maxLength={600} value={justificacion} onChange={(e) => setJustificacion(e.target.value)} autoFocus />
                <small>{justificacion.trim().length} / mínimo 15 caracteres</small>
              </label>
            )}
            <div className="dialog-actions">
              <button type="button" className="btn btn-ghost" onClick={() => setPreview(null)} autoFocus={!preview.data.requiereJustificacion}>
                Cancelar
              </button>
              <button
                type="button"
                className={preview.data.requiereJustificacion ? "btn btn-danger" : "btn btn-primary"}
                disabled={preview.data.requiereJustificacion && justificacion.trim().length < 15}
                onClick={() => void executePreview()}
              >
                Confirmar y ejecutar
              </button>
            </div>
          </section>
        </div>
      )}
      <ConfirmDialog
        open={confirmReset}
        title="Iniciar un caso nuevo"
        message="Se descarta el caso actual de esta pantalla. Las evidencias ya registradas se conservan en el historial."
        confirmText="Nuevo caso"
        onConfirm={() => void resetCase()}
        onCancel={() => setConfirmReset(false)}
      />
    </article>
  );
}
