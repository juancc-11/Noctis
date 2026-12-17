import { useCallback, useEffect, useMemo, useState } from "react";
import SectionScaffold from "../common/SectionScaffold";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import ConfirmDialog from "../common/ConfirmDialog";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import { api, errorText } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import { formatTime } from "../../state/status";
import { formatBytes } from "../../state/format";
import type { EvidenceOverview, EvidenceRecord, RegistroEstado } from "../../types/inventory";
import type { PendingReport, RemoteCopy, ReportResult } from "../../types/maintenance";

const REGISTRO: Record<RegistroEstado, { text: string; tone: "success" | "warning" | "info" }> = {
  remoto: { text: "En el equipo", tone: "success" },
  pendiente: { text: "Evidencia pendiente", tone: "warning" },
  local: { text: "Local", tone: "info" },
};

const COPY: Record<RemoteCopy["estado"], { text: string; tone: "success" | "error" | "warning" }> = {
  verificada: { text: "Copia verificada (SHA-256)", tone: "success" },
  fallida: { text: "Copia fallida", tone: "error" },
  pendiente: { text: "Pendiente", tone: "warning" },
};

interface Filters {
  texto: string;
  equipo: string;
  accion: string;
  resultado: string;
  verificado: "" | "si" | "no";
  registro: "" | RegistroEstado;
  sesion: "actual" | "todas";
  desde: string;
  hasta: string;
}

const EMPTY: Filters = { texto: "", equipo: "", accion: "", resultado: "", verificado: "", registro: "", sesion: "actual", desde: "", hasta: "" };
const actionNumber = (a: string) => a.split(" ")[0];

/** Acciones 29 y 30: historial con filtros, sincronización de pendientes e informe individual. */
export default function HistoryReports() {
  const { student, refreshPending, preferences } = useNoctis();
  const [data, setData] = useState<EvidenceOverview | null>(null);
  const [filters, setFilters] = useState<Filters>(EMPTY);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [report, setReport] = useState<ReportResult | null>(null);
  const [reportError, setReportError] = useState<string | null>(null);
  const [pendingReports, setPendingReports] = useState<PendingReport[]>([]);
  const [confirmClear, setConfirmClear] = useState(false);

  const load = useCallback(async () => {
    const res = await api.getEvidence(5000);
    if (res.resultado) setData(res.resultado);
    setPendingReports(await api.listPendingReports().catch(() => []));
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  // Limpia la vista: el backend archiva los registros (no los borra) y conserva los pendientes.
  async function clearHistory() {
    setConfirmClear(false);
    setBusy("clear");
    setMessage(null);
    try {
      const res = await api.clearHistory();
      const r = res.resultado;
      if (r) {
        setMessage({
          ok: true,
          text:
            r.archivados === 0
              ? "El historial ya estaba vacío."
              : `Historial limpiado: ${r.archivados} registro(s) archivados en ${r.archivo}. Se conservan para el informe${r.pendientesConservados ? ` y ${r.pendientesConservados} pendiente(s) siguen en cola` : ""}.`,
        });
      } else setMessage({ ok: false, text: res.error ?? "No se pudo limpiar el historial." });
    } catch (caught) {
      setMessage({ ok: false, text: errorText(caught) });
    } finally {
      setBusy(null);
      await load();
    }
  }

  const records = data?.historial ?? [];
  const pendingSet = useMemo(() => new Set(data?.pendientes ?? []), [data]);
  const effective = (r: EvidenceRecord): RegistroEstado => (pendingSet.has(r.operacion) ? "pendiente" : r.registro === "pendiente" ? "remoto" : r.registro);
  const options = useMemo(
    () => ({
      equipos: [...new Set(records.map((r) => r.equipo))].sort(),
      acciones: [...new Set(records.map((r) => r.accion))].sort((a, b) => Number(actionNumber(a)) - Number(actionNumber(b)) || a.localeCompare(b)),
      resultados: [...new Set(records.map((r) => r.resultado))].sort(),
    }),
    [records],
  );
  const filtered = useMemo(() => {
    const t = filters.texto.trim().toLowerCase();
    const from = filters.desde ? new Date(`${filters.desde}T00:00:00`).getTime() : null;
    const to = filters.hasta ? new Date(`${filters.hasta}T23:59:59`).getTime() : null;
    return records.filter((r) => {
      const when = new Date(r.fecha).getTime();
      return (
        (filters.sesion === "todas" || !student || r.sesion === student.sesion) &&
        (!filters.equipo || r.equipo === filters.equipo) &&
        (!filters.accion || r.accion === filters.accion) &&
        (!filters.resultado || r.resultado === filters.resultado) &&
        (!filters.verificado || r.verificado === (filters.verificado === "si")) &&
        (!filters.registro || effective(r) === filters.registro) &&
        (from === null || when >= from) &&
        (to === null || when <= to) &&
        (!t || [r.accion, r.equipo, r.parametros, r.error ?? "", r.evidencia ?? "", r.origen ?? "", r.destino ?? "", r.operacion].join(" ").toLowerCase().includes(t))
      );
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [records, filters, student, pendingSet]);

  async function sync() {
    setBusy("Sincronizando evidencias e informes pendientes");
    setMessage(null);
    try {
      const [ev, rep] = await Promise.all([api.syncPendingEvidence(), api.syncPendingReports()]);
      const parts = [];
      if (ev.resultado) parts.push(`evidencias sincronizadas ${ev.resultado.sincronizadas}, pendientes ${ev.resultado.pendientes}`);
      if (rep.resultado) parts.push(`informes copiados ${rep.resultado.copiadas}, pendientes ${rep.resultado.pendientes.length}`);
      const errors = [...(ev.resultado?.errores ?? []), ...(rep.resultado?.errores ?? [])];
      setMessage({ ok: errors.length === 0, text: `${parts.join(" · ")}${errors.length ? ` · ${errors.join("; ")}` : ""}` });
    } catch (caught) {
      setMessage({ ok: false, text: errorText(caught) });
    } finally {
      setBusy(null);
      await load();
      void refreshPending();
    }
  }

  async function generate() {
    setBusy("Generando el informe y copiándolo a los equipos disponibles");
    setReportError(null);
    try {
      const res = await api.generateReport();
      setReport(res.resultado);
      if (res.error) setReportError(res.error);
    } catch (caught) {
      setReportError(errorText(caught));
    } finally {
      setBusy(null);
      await load();
      void refreshPending();
    }
  }

  const set = <K extends keyof Filters>(k: K, v: Filters[K]) => setFilters((f) => ({ ...f, [k]: v }));
  const pendingCount = data?.pendientes.length ?? 0;
  const reportReason = !student ? "Crea tu perfil primero." : !preferences.carpetaLocal ? "Elige la carpeta local (el informe se guarda en <ID>/Informes)." : null;

  return (
    <SectionScaffold index={7} requirement={student ? undefined : "Crear tu perfil"}>
      <article className="glass-card span-12">
        <div className="card-title">
          <h2>
            Informe de actividad
          </h2>
          <span className="input-row" style={{ flex: "none", alignItems: "center" }}>
            {reportReason && <span className="hint">{reportReason}</span>}
            <button type="button" className="btn btn-primary" disabled={Boolean(reportReason) || Boolean(busy)} onClick={() => void generate()}>
              Generar informe
            </button>
          </span>
        </div>
        <p className="subtle">
          Reúne identidad, dispositivos, acciones, errores, transferencias y evidencias de la sesión actual. Se guarda en la carpeta local y en Informes
          de cada equipo con sesión y carpeta preparada; los demás quedan como copia pendiente.
        </p>
        {busy && <NoctisLoadingBar compact mode="indeterminate" status="running" phaseLabel={busy} />}
        {reportError && <ErrorCard message={reportError} nextStep="Revisa la carpeta local y las sesiones con los equipos." />}
        {report && (
          <div className="result-card" style={{ marginTop: 10 }}>
            <header>
              <h3>{report.nombre}</h3>
              <StatusBadge text="Copia local guardada" tone="success" />
            </header>
            <dl className="kv">
              <dt>Archivo local</dt>
              <dd className="mono copyable">{report.archivoLocal}</dd>
              <dt>SHA-256</dt>
              <dd className="hash copyable">{report.sha256}</dd>
              <dt>Contenido</dt>
              <dd>
                {report.registros} registro(s) · {formatBytes(report.bytes)} · {formatTime(report.fecha)}
              </dd>
            </dl>
            <table className="noctis-table">
              <thead>
                <tr>
                  <th>Equipo</th>
                  <th>Copia remota</th>
                  <th>Ruta / motivo</th>
                </tr>
              </thead>
              <tbody>
                {report.copias.map((c) => (
                  <tr key={c.deviceId}>
                    <td>{c.equipo}</td>
                    <td>
                      <StatusBadge {...COPY[c.estado]} />
                    </td>
                    <td className="mono">{c.ruta ?? c.detalle}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {pendingReports.length > 0 && (
          <p className="subtle" style={{ marginTop: 8 }}>
            Copias de informe pendientes: {pendingReports.map((p) => `${p.equipo} (${p.motivo})`).join(" · ")}. Se envían con «Sincronizar pendientes»
            cuando el equipo esté disponible.
          </p>
        )}
      </article>

      <article className="glass-card is-table span-12">
        <div className="card-title">
          <h2>
            Historial de operaciones
          </h2>
          <span className="input-row" style={{ flex: "none", alignItems: "center" }}>
            <StatusBadge
              text={pendingCount + pendingReports.length ? `${pendingCount} evidencia(s) y ${pendingReports.length} informe(s) pendientes` : "Sin pendientes"}
              tone={pendingCount + pendingReports.length ? "warning" : "success"}
            />
            <button type="button" className="btn btn-sm" onClick={() => void load()}>
              Actualizar
            </button>
            <button type="button" className="btn btn-sm btn-primary" disabled={(!pendingCount && !pendingReports.length) || Boolean(busy)} onClick={() => void sync()}>
              Sincronizar pendientes
            </button>
            <button type="button" className="btn btn-sm btn-danger" disabled={!records.length || Boolean(busy)} onClick={() => setConfirmClear(true)}>
              Limpiar historial
            </button>
          </span>
        </div>
        <ConfirmDialog
          open={confirmClear}
          title="Limpiar historial de operaciones"
          message={`Se retiran de esta vista ${data?.total ?? records.length} registro(s). No se borran: quedan archivados en este computador y el informe individual los sigue incluyendo. Las evidencias pendientes se conservan en cola y el actividad.csv de los equipos no se modifica.`}
          confirmText="Limpiar historial"
          danger
          onConfirm={() => void clearHistory()}
          onCancel={() => setConfirmClear(false)}
        />
        {message && <p className={message.ok ? "form-message ok" : "form-message err"}>{message.text}</p>}

        <div className="filters">
          <label className="field">
            <span>Buscar</span>
            <input className="input" value={filters.texto} onChange={(e) => set("texto", e.target.value)} placeholder="Ruta, error, parámetro…" />
          </label>
          <label className="field">
            <span>Sesión</span>
            <select className="input" value={filters.sesion} onChange={(e) => set("sesion", e.target.value as Filters["sesion"])}>
              <option value="actual">Sesión actual</option>
              <option value="todas">Todas las sesiones</option>
            </select>
          </label>
          <label className="field">
            <span>Equipo</span>
            <select className="input" value={filters.equipo} onChange={(e) => set("equipo", e.target.value)}>
              <option value="">Todos</option>
              {options.equipos.map((x) => (
                <option key={x}>{x}</option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Acción</span>
            <select className="input" value={filters.accion} onChange={(e) => set("accion", e.target.value)}>
              <option value="">Todas</option>
              {options.acciones.map((x) => (
                <option key={x}>{x}</option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Resultado</span>
            <select className="input" value={filters.resultado} onChange={(e) => set("resultado", e.target.value)}>
              <option value="">Todos</option>
              {options.resultados.map((x) => (
                <option key={x}>{x}</option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Verificación</span>
            <select className="input" value={filters.verificado} onChange={(e) => set("verificado", e.target.value as Filters["verificado"])}>
              <option value="">Todas</option>
              <option value="si">Verificadas</option>
              <option value="no">Solo ejecutadas</option>
            </select>
          </label>
          <label className="field">
            <span>Registro</span>
            <select className="input" value={filters.registro} onChange={(e) => set("registro", e.target.value as Filters["registro"])}>
              <option value="">Todos</option>
              <option value="remoto">En el equipo</option>
              <option value="pendiente">Pendiente</option>
              <option value="local">Local</option>
            </select>
          </label>
          <label className="field">
            <span>Desde</span>
            <input className="input" type="date" value={filters.desde} onChange={(e) => set("desde", e.target.value)} />
          </label>
          <label className="field">
            <span>Hasta</span>
            <input className="input" type="date" value={filters.hasta} onChange={(e) => set("hasta", e.target.value)} />
          </label>
          <button type="button" className="btn btn-sm btn-ghost" onClick={() => setFilters(EMPTY)}>
            Limpiar filtros
          </button>
        </div>

        {filtered.length === 0 ? (
          <div className="empty-state">
            <strong>{records.length === 0 ? "Aún no hay operaciones registradas" : "Ningún registro coincide con los filtros"}</strong>
            <span>Cada acción queda aquí con su resultado, su verificación y dónde se guardó la evidencia.</span>
          </div>
        ) : (
          <div className="table-scroll">
            <table className="noctis-table">
              <thead>
                <tr>
                  <th>Fecha</th>
                  <th>Acción</th>
                  <th>Equipo</th>
                  <th>Resultado</th>
                  <th>Verificación</th>
                  <th>Evidencia</th>
                </tr>
              </thead>
              <tbody>
                {filtered.slice(0, 500).map((r) => (
                  <tr key={r.operacion} title={[r.parametros, r.origen && `origen: ${r.origen}`, r.destino && `destino: ${r.destino}`, r.error && `error: ${r.error}`, r.evidencia].filter(Boolean).join("\n")}>
                    <td>{formatTime(r.fecha)}</td>
                    <td>{r.accion}</td>
                    <td>{r.equipo}</td>
                    <td>
                      <StatusBadge text={r.resultado} tone={r.resultado === "completado" || r.resultado === "verificada" ? "success" : r.resultado === "fallido" ? "error" : "info"} />
                    </td>
                    <td>
                      <StatusBadge text={r.verificado ? "Verificada" : "Solo ejecutada"} tone={r.verificado ? "success" : "neutral"} />
                    </td>
                    <td>
                      <StatusBadge {...REGISTRO[effective(r)]} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            <p className="subtle" style={{ marginTop: 8 }}>
              {filtered.length} de {data?.total ?? 0} registro(s){filtered.length > 500 ? " (se muestran los 500 más recientes)" : ""}. Pasa el mouse sobre una fila para
              ver parámetros, rutas y errores.
            </p>
          </div>
        )}
      </article>
    </SectionScaffold>
  );
}
