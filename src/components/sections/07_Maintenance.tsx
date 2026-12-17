import { useMemo, useState } from "react";
import { FileText, Folder, Link2 } from "lucide-react";
import SectionScaffold from "../common/SectionScaffold";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import ConfirmDialog from "../common/ConfirmDialog";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import { api, errorText } from "../../services/api";
import { formatBytes } from "../../state/format";
import { formatTime } from "../../state/status";
import { useNoctis } from "../../state/NoctisContext";
import type { CleanItem, CleanReport, TempAnalysis } from "../../types/maintenance";

const RESULT: Record<CleanItem["estado"], { text: string; tone: "success" | "error" | "neutral" | "warning" }> = {
  eliminado: { text: "Eliminado", tone: "success" },
  fallido: { text: "Falló", tone: "error" },
  no_existe: { text: "Ya no existía", tone: "neutral" },
  omitido: { text: "Incluido en carpeta", tone: "neutral" },
};

/** Acciones 27 y 28: análisis sin modificaciones y limpieza solo de lo seleccionado y confirmado. */
export default function Maintenance() {
  const { selectedDevice, connections, student } = useNoctis();
  const [analysis, setAnalysis] = useState<TempAnalysis | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<CleanReport | null>(null);
  const [confirm, setConfirm] = useState(false);

  const conn = selectedDevice ? connections[selectedDevice.id] : undefined;
  const reason = !student
    ? "Crea tu perfil en Equipos y conexiones."
    : !selectedDevice
      ? "Selecciona un equipo."
      : !conn?.activa
        ? `Conéctate a ${selectedDevice.nombre}.`
        : !conn.carpetaLista
          ? `Prepara tu espacio de trabajo en ${selectedDevice.nombre}.`
          : null;

  async function analyze() {
    if (!selectedDevice) return;
    setBusy("Analizando Temporales (sin modificar nada)");
    setError(null);
    setReport(null);
    setSelected(new Set());
    try {
      const res = await api.analyzeTemp(selectedDevice.id);
      setAnalysis(res.resultado);
      if (res.error) setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  async function clean() {
    if (!selectedDevice) return;
    setConfirm(false);
    setBusy("Eliminando los elementos confirmados y midiendo el espacio liberado");
    setError(null);
    try {
      const res = await api.cleanTemp(selectedDevice.id, [...selected]);
      setReport(res.resultado);
      if (res.error && !res.resultado) setError(res.error);
      setAnalysis(null);
      setSelected(new Set());
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  // Un elemento dentro de una carpeta seleccionada ya queda incluido.
  const covered = (ruta: string) => [...selected].some((s) => s !== ruta && ruta.startsWith(`${s}/`));
  const toggle = (ruta: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(ruta)) next.delete(ruta);
      else next.add(ruta);
      return next;
    });
  const selectedBytes = useMemo(() => {
    if (!analysis) return 0;
    return analysis.entradas
      .filter((e) => e.tipo === "archivo" && [...selected].some((s) => e.ruta === s || e.ruta.startsWith(`${s}/`)))
      .reduce((sum, e) => sum + e.bytes, 0);
  }, [analysis, selected]);

  return (
    <SectionScaffold index={6} requirement={reason ? "Sesión y espacio de trabajo" : undefined}>
      <article className="glass-card is-table span-12">
        <div className="card-title">
          <h2>
            Temporales de práctica
          </h2>
          {analysis && <span className="hint mono copyable">{analysis.carpeta}</span>}
        </div>
        {reason ? (
          <div className="empty-state">
            <strong>No disponible</strong>
            <span>{reason}</span>
          </div>
        ) : (
          <div className="stack">
            <div className="form-actions" style={{ marginTop: 0 }}>
              <span className="hint">Solo se revisa tu carpeta Temporales; nunca se sale de ella ni se siguen accesos directos.</span>
              <button type="button" className="btn" disabled={Boolean(busy)} onClick={() => void analyze()}>
                Analizar (27)
              </button>
              <button type="button" className="btn btn-danger" disabled={Boolean(busy) || selected.size === 0} onClick={() => setConfirm(true)}>
                Limpiar seleccionados (28)
              </button>
            </div>
            {busy && <NoctisLoadingBar compact mode="indeterminate" status="running" phaseLabel={busy} />}
            {error && <ErrorCard message={error} nextStep="Comprueba la sesión y que exista la carpeta Temporales." />}

            {analysis && (
              <>
                <div className="chips">
                  <span className="chip chip-info">Total: {formatBytes(analysis.totalBytes)}</span>
                  <span className="chip chip-info">{analysis.archivos} archivo(s)</span>
                  <span className="chip chip-info">{analysis.carpetas} carpeta(s)</span>
                  {analysis.enlaces > 0 && <span className="chip chip-warn">{analysis.enlaces} enlace(s) (no se siguen)</span>}
                  {analysis.truncado && <span className="chip chip-err">Listado incompleto: se alcanzó el límite</span>}
                  <span className="chip chip-ok">Análisis sin modificaciones · {formatTime(analysis.fecha)}</span>
                </div>
                {analysis.entradas.length === 0 ? (
                  <div className="empty-state">
                    <strong>Temporales está vacía</strong>
                    <span>No hay candidatos para limpiar.</span>
                  </div>
                ) : (
                  <div className="table-scroll">
                    <table className="noctis-table">
                      <thead>
                        <tr>
                          <th style={{ width: 40 }} aria-label="Seleccionar" />
                          <th>Elemento</th>
                          <th>Tipo</th>
                          <th>Tamaño</th>
                          <th>Modificado</th>
                        </tr>
                      </thead>
                      <tbody>
                        {analysis.entradas.map((e) => {
                          const inherited = covered(e.ruta);
                          return (
                            <tr key={e.ruta} className={selected.has(e.ruta) || inherited ? "is-selected" : undefined}>
                              <td>
                                <input
                                  type="checkbox"
                                  aria-label={`Seleccionar ${e.ruta}`}
                                  checked={selected.has(e.ruta) || inherited}
                                  disabled={inherited}
                                  onChange={() => toggle(e.ruta)}
                                />
                              </td>
                              <td>
                                <span className="file-name" style={{ paddingLeft: e.nivel * 18 }}>
                                  {e.tipo === "carpeta" ? <Folder size={16} color="var(--chalky)" /> : e.tipo === "enlace" ? <Link2 size={16} /> : <FileText size={16} />}
                                  {e.nombre}
                                </span>
                              </td>
                              <td>{e.tipo === "enlace" ? <StatusBadge text="Enlace (se borra el enlace, no su destino)" tone="warning" /> : e.tipo}</td>
                              <td className="num">{formatBytes(e.bytes)}</td>
                              <td>{e.modificado ? formatTime(e.modificado) : "—"}</td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                )}
                <p className="subtle">
                  Seleccionados: {selected.size} elemento(s) · {formatBytes(selectedBytes)} esperados. El espacio liberado real se mide con un nuevo
                  análisis después de eliminar.
                </p>
              </>
            )}

            {report && (
              <div className="result-card">
                <header>
                  <h3>Resultado de la limpieza</h3>
                  <StatusBadge text={report.fallidos === 0 ? "Completada" : `${report.fallidos} con error`} tone={report.fallidos === 0 ? "success" : "error"} />
                </header>
                <table className="noctis-table">
                  <thead>
                    <tr>
                      <th />
                      <th>Antes</th>
                      <th>Después</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>Espacio ocupado en Temporales</td>
                      <td className="num">{formatBytes(report.antesBytes)}</td>
                      <td className="num">{formatBytes(report.despuesBytes)}</td>
                    </tr>
                    <tr>
                      <td>Archivos</td>
                      <td className="num">{report.antesArchivos}</td>
                      <td className="num">{report.despuesArchivos}</td>
                    </tr>
                  </tbody>
                </table>
                <p>
                  Espacio efectivamente liberado: <strong className="mono">{formatBytes(report.liberadoBytes)}</strong>
                </p>
                <table className="noctis-table">
                  <thead>
                    <tr>
                      <th>Elemento</th>
                      <th>Resultado</th>
                      <th>Bytes</th>
                      <th>Detalle</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.resultados.map((r) => (
                      <tr key={r.ruta}>
                        <td className="mono">{r.ruta}</td>
                        <td>
                          <StatusBadge {...RESULT[r.estado]} />
                        </td>
                        <td className="num">{formatBytes(r.bytes)}</td>
                        <td className="subtle">{r.error ?? ""}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}
      </article>

      <ConfirmDialog
        open={confirm}
        title="Eliminar elementos seleccionados"
        message={`Se eliminarán ${selected.size} elemento(s) de Temporales en ${selectedDevice?.nombre ?? ""} (${formatBytes(selectedBytes)}). Cada ruta se revalida antes de borrar; los enlaces se eliminan sin tocar su destino. Esta acción no se puede deshacer.`}
        confirmText="Eliminar"
        danger
        onConfirm={() => void clean()}
        onCancel={() => setConfirm(false)}
      />
    </SectionScaffold>
  );
}
