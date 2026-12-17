import { useState } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import { api, errorText } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import type { DeviceFolderResult, ItemStatus, PrepareReport } from "../../types/inventory";

const CHIP: Record<string, string> = { CREADO: "chip chip-ok", EXISTE: "chip chip-info", OK: "chip chip-ok", FALLO: "chip chip-err", NO: "chip chip-err" };
const LABEL: Record<string, string> = { CREADO: "creado", EXISTE: "conservado", FALLO: "falló", OK: "existe", NO: "falta" };

function Items({ items }: { items: ItemStatus[] }) {
  const visible = items.filter((i) => LABEL[i.estado]);
  return (
    <div className="chips">
      {visible.map((i) => (
        <span key={`${i.estado}-${i.elemento}`} className={CHIP[i.estado]} title={i.detalle ?? undefined}>
          {i.elemento === "." ? "carpeta" : i.elemento}: {LABEL[i.estado]}
        </span>
      ))}
    </div>
  );
}

function ResultCard({ result }: { result: DeviceFolderResult }) {
  const badge =
    result.estado === "completado"
      ? { text: "Preparada y verificada", tone: "success" as const }
      : result.estado === "sin_sesion"
        ? { text: "Sin sesión", tone: "warning" as const }
        : { text: "Falló", tone: "error" as const };
  return (
    <div className="result-card">
      <header>
        <h3>{result.equipo}</h3>
        <StatusBadge {...badge} />
      </header>
      {result.ruta && <code className="path-value copyable" title="Clic para copiar">{result.ruta}</code>}
      {result.elementos.length > 0 && (
        <>
          <span className="subtle">Ejecución</span>
          <Items items={result.elementos} />
        </>
      )}
      {result.verificacion.length > 0 && (
        <>
          <span className="subtle">Verificación independiente</span>
          <Items items={result.verificacion} />
        </>
      )}
      {result.error && <p className="form-message err">{result.error}</p>}
      <span className="subtle">{result.tiempo} ms</span>
      {result.instrucciones.length > 0 && (
        <details className="instructions">
          <summary>Instrucciones ejecutadas ({result.instrucciones.length})</summary>
          {result.instrucciones.map((ins, i) => (
            <pre className="code-block copyable" title="Clic para copiar" key={i}>
              {ins}
            </pre>
          ))}
        </details>
      )}
    </div>
  );
}

/** Acción 7: preparar la carpeta del estudiante en cada equipo accesible y en la carpeta local. */
export default function FoldersCard() {
  const { student, devices, connections, preferences, refreshConnections, refreshPending } = useNoctis();
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<PrepareReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  const liveCount = Object.values(connections).filter((c) => c.activa).length;
  const reason = !student
    ? "Crea tu perfil primero."
    : devices.length === 0
      ? "Registra los equipos."
      : liveCount === 0 && !preferences.carpetaLocal
        ? "Conecta al menos un equipo o elige la carpeta local."
        : null;

  async function prepare() {
    setBusy(true);
    setError(null);
    try {
      const res = await api.prepareStudentFolders();
      setReport(res.resultado);
      if (res.estado !== "completado") setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(false);
      await refreshConnections();
      void refreshPending();
    }
  }

  return (
    <article className="glass-card span-12">
      <div className="card-title">
        <h2>Tu espacio de trabajo en los equipos</h2>
        <StatusBadge text={`${liveCount} de ${devices.length} equipo(s) con sesión`} tone={liveCount ? "info" : "neutral"} />
      </div>
      <p className="subtle">
        Crea <code>{student?.id ?? "<ID>"}</code> con Archivos, Respaldos, Restaurados, Evidencias, Informes y Temporales, además de identificacion.txt y
        actividad.csv. Nada de lo que ya exista se borra, y el resultado se comprueba en cada equipo.
      </p>
      <div className="form-actions">
        {reason && <span className="hint">{reason}</span>}
        <button type="button" className="btn btn-primary" disabled={Boolean(reason) || busy} onClick={() => void prepare()}>
          {busy ? "Preparando…" : "Preparar carpetas"}
        </button>
      </div>
      {busy && <NoctisLoadingBar mode="indeterminate" phaseLabel="Creando y verificando carpetas en los equipos" status="running" compact />}
      {error && !busy && <ErrorCard message={error} nextStep="Revisa el detalle de cada equipo abajo." />}
      {report && !busy && (
        <div className="stack" style={{ marginTop: 12 }}>
          <div className="result-grid">
            {report.equipos.map((r) => (
              <ResultCard key={r.deviceId ?? r.equipo} result={r} />
            ))}
            <ResultCard result={report.local} />
          </div>
          {report.sincronizacion && (
            <p className="subtle">
              Registros pendientes sincronizados: {report.sincronizacion.sincronizadas} · siguen pendientes: {report.sincronizacion.pendientes}
            </p>
          )}
        </div>
      )}
    </article>
  );
}
