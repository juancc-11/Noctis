import { useCallback, useEffect, useState } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import { api, errorText } from "../../services/api";
import { formatBytes } from "../../state/format";
import { formatTime } from "../../state/status";
import type { Device } from "../../types/inventory";
import type { BackupInfo, BackupReport, FileComparison, RestoreReport } from "../../types/files";

const CHECK: Record<FileComparison["estado"], { text: string; tone: "success" | "error" | "warning" }> = {
  coincide: { text: "Coincide", tone: "success" },
  diferente: { text: "Diferente", tone: "error" },
  falta: { text: "Falta", tone: "error" },
  adicional: { text: "Adicional", tone: "warning" },
};

/** Acciones 25 y 26: respaldo con manifiesto y restauración separada con comparación de integridad. */
export default function BackupCard({ device, disabledReason, currentPath }: { device: Device; disabledReason: string | null; currentPath: string }) {
  const [folder, setFolder] = useState("Archivos");
  const [backups, setBackups] = useState<BackupInfo[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [backup, setBackup] = useState<BackupReport | null>(null);
  const [restore, setRestore] = useState<RestoreReport | null>(null);

  const refresh = useCallback(async () => {
    const res = await api.listBackups(device.id);
    if (res.resultado) setBackups(res.resultado);
  }, [device.id]);

  useEffect(() => {
    if (!disabledReason) void refresh().catch(() => undefined);
  }, [disabledReason, refresh]);

  const protectedFolder = /^(respaldos|restaurados|restauraciones)(\/|$)/i.test(folder.trim());

  async function doBackup() {
    setBusy("Calculando sumas, empaquetando y escribiendo el manifiesto");
    setError(null);
    setRestore(null);
    try {
      const res = await api.createBackup(device.id, folder.trim());
      setBackup(res.resultado);
      if (res.error) setError(res.error);
      await refresh();
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  async function doRestore(name: string) {
    setBusy(`Restaurando ${name} en una carpeta separada y comparando con el manifiesto`);
    setError(null);
    setBackup(null);
    try {
      const res = await api.restoreBackup(device.id, name);
      setRestore(res.resultado);
      if (res.error && !res.resultado) setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  return (
    <article className="glass-card span-12">
      <div className="card-title">
        <h2>
          Respaldo y restauración
        </h2>
        <span className="hint">Paquete en Respaldos · restauración en Restaurados</span>
      </div>
      {disabledReason ? (
        <div className="empty-state">
          <strong>No disponible</strong>
          <span>{disabledReason}</span>
        </div>
      ) : (
        <div className="stack">
          <div className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }}>
            <label className="field" style={{ flex: 1, minWidth: 260 }}>
              <span>Carpeta personal a respaldar (vacío = carpeta completa, sin Respaldos)</span>
              <input className="input mono" value={folder} onChange={(e) => setFolder(e.target.value)} placeholder="Archivos" />
            </label>
            {currentPath && (
              <button type="button" className="btn btn-sm btn-ghost" onClick={() => setFolder(currentPath)}>
                Usar la carpeta abierta ({currentPath})
              </button>
            )}
            <button type="button" className="btn btn-primary" disabled={Boolean(busy) || protectedFolder} onClick={() => void doBackup()}>
              Crear respaldo (25)
            </button>
          </div>
          {protectedFolder && <p className="form-message err">No se puede respaldar Respaldos ni Restaurados: el respaldo se incluiría a sí mismo.</p>}
          {busy && <NoctisLoadingBar compact mode="indeterminate" status="running" phaseLabel={busy} />}
          {error && <ErrorCard message={error} nextStep="Revisa que la carpeta exista y tenga archivos, y que la sesión siga activa." />}

          {backup && (
            <div className="result-card">
              <header>
                <h3>Respaldo {backup.nombre}</h3>
                <StatusBadge text={backup.paqueteSha256 ? "Paquete creado y sumado" : "Paquete sin suma"} tone={backup.paqueteSha256 ? "success" : "warning"} />
              </header>
              <dl className="kv">
                <dt>Origen</dt>
                <dd className="mono copyable">{backup.origen}</dd>
                <dt>Paquete</dt>
                <dd className="mono copyable">
                  {backup.paquete} ({formatBytes(backup.paqueteBytes)})
                </dd>
                <dt>Manifiesto</dt>
                <dd className="mono copyable">{backup.manifiesto}</dd>
                <dt>Contenido</dt>
                <dd>
                  {backup.archivos.length} archivo(s), {formatBytes(backup.totalBytes)} · {formatTime(backup.fecha)}
                </dd>
                <dt>SHA-256 del paquete</dt>
                <dd className="hash copyable">{backup.paqueteSha256 ?? "—"}</dd>
              </dl>
              <details className="instructions">
                <summary>Manifiesto ({backup.archivos.length} archivos)</summary>
                <table className="noctis-table">
                  <thead>
                    <tr>
                      <th>Ruta</th>
                      <th>Bytes</th>
                      <th>SHA-256</th>
                    </tr>
                  </thead>
                  <tbody>
                    {backup.archivos.slice(0, 200).map((a) => (
                      <tr key={a.ruta}>
                        <td className="mono">{a.ruta}</td>
                        <td className="num">{a.bytes.toLocaleString("es")}</td>
                        <td className="hash">{a.sha256}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </details>
            </div>
          )}

          <div className="table-scroll">
            <table className="noctis-table">
              <thead>
                <tr>
                  <th>Respaldo</th>
                  <th>Tamaño</th>
                  <th>Fecha</th>
                  <th>Manifiesto</th>
                  <th aria-label="Acciones" />
                </tr>
              </thead>
              <tbody>
                {backups.length === 0 && (
                  <tr>
                    <td colSpan={5} className="subtle">
                      Aún no hay respaldos en Respaldos.
                    </td>
                  </tr>
                )}
                {backups.map((b) => (
                  <tr key={b.nombre}>
                    <td className="mono">{b.nombre}</td>
                    <td className="num">{formatBytes(b.bytes)}</td>
                    <td>{b.fecha ? formatTime(b.fecha) : "—"}</td>
                    <td>
                      <StatusBadge text={b.manifiesto ? "Disponible" : "Falta"} tone={b.manifiesto ? "success" : "error"} />
                    </td>
                    <td className="actions">
                      <button type="button" className="btn btn-sm" disabled={Boolean(busy) || !b.manifiesto} onClick={() => void doRestore(b.nombre)}>
                        Restaurar (26)
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          {restore && (
            <div className="result-card">
              <header>
                <h3>Restauración de {restore.respaldo}</h3>
                <StatusBadge
                  text={restore.verificado ? `Integridad verificada: ${restore.coinciden}/${restore.esperados}` : `Diferencias: ${restore.coinciden}/${restore.esperados} coinciden`}
                  tone={restore.verificado ? "success" : "error"}
                />
              </header>
              <dl className="kv">
                <dt>Carpeta restaurada</dt>
                <dd className="mono copyable">{restore.destino}</dd>
                <dt>Originales</dt>
                <dd>No se modificaron (la restauración va a una carpeta separada).</dd>
              </dl>
              <table className="noctis-table">
                <thead>
                  <tr>
                    <th>Archivo</th>
                    <th>Comparación</th>
                    <th>SHA-256 obtenido</th>
                  </tr>
                </thead>
                <tbody>
                  {restore.comparacion.slice(0, 200).map((c) => (
                    <tr key={c.ruta}>
                      <td className="mono">{c.ruta}</td>
                      <td>
                        <StatusBadge {...CHECK[c.estado]} />
                      </td>
                      <td className="hash">{c.obtenido ?? "—"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <details className="instructions">
                <summary>Instrucciones ejecutadas</summary>
                <pre className="code-block copyable">{restore.instrucciones.join("\n\n")}</pre>
              </details>
            </div>
          )}
        </div>
      )}
    </article>
  );
}
