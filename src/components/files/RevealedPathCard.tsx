import { useState, type FormEvent } from "react";
import { FileText, Folder } from "lucide-react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import ConfirmDialog from "../common/ConfirmDialog";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import TransferReportView from "./TransferReportView";
import { api, errorText } from "../../services/api";
import { formatBytes, newOpId } from "../../state/format";
import { useNoctis } from "../../state/NoctisContext";
import type { FolderListing, TransferReport } from "../../types/files";

/**
 * Acción 31: excepción de lectura controlada. Solo en el equipo autorizado (BOSGAME); la ruta la entrega
 * el docente el día de la evaluación y no está fija en el código. El original nunca se modifica.
 */
export default function RevealedPathCard() {
  const { devices, connections, student, preferences } = useNoctis();
  const authorized = devices.filter((d) => d.recuperacionAutorizada);
  const [deviceId, setDeviceId] = useState(authorized[0]?.id ?? "");
  const [ruta, setRuta] = useState("");
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<TransferReport | null>(null);
  const [overwrite, setOverwrite] = useState<{ archivo: string; message: string } | null>(null);

  const device = authorized.find((d) => d.id === deviceId) ?? authorized[0];
  const reason = !student
    ? "Crea tu perfil primero."
    : authorized.length === 0
      ? "Ningún equipo lo permite. En el inventario, edita el equipo y marca «Permitir recuperar archivos desde otras carpetas»."
      : !device || !connections[device.id]?.activa
        ? `Conéctate a ${device?.nombre ?? "un equipo autorizado"} para recuperar archivos.`
        : !preferences.carpetaLocal
          ? "Elige la carpeta local de trabajo (se descargará en <ID>/Recuperados)."
          : null;

  async function list(event?: FormEvent) {
    event?.preventDefault();
    if (!device) return;
    setBusy("Leyendo la carpeta revelada…");
    setError(null);
    setListing(null);
    try {
      const res = await api.listRevealed(device.id, ruta);
      if (res.resultado) setListing(res.resultado);
      else setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  async function recover(archivo: string, sobrescribir: boolean) {
    if (!device) return;
    setBusy(`Recuperando ${archivo}…`);
    setError(null);
    try {
      const res = await api.recoverFile(device.id, newOpId(), ruta, archivo, sobrescribir);
      if (res.resultado?.conflicto) {
        setOverwrite({ archivo, message: res.error ?? "El archivo ya existe en Recuperados." });
        return;
      }
      setReport(res.resultado);
      if (res.error && !res.resultado) setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  return (
    <article className="glass-card is-table span-12">
      <div className="card-title">
        <h2>
          Recuperar desde otra carpeta
        </h2>
        <StatusBadge text="Solo lectura · el original no se modifica" tone="info" />
      </div>
      {reason ? (
        <div className="empty-state">
          <strong>No disponible</strong>
          <span>{reason}</span>
        </div>
      ) : (
        <div className="stack">
          <form className="input-row" style={{ alignItems: "flex-end", flexWrap: "wrap" }} onSubmit={(e) => void list(e)}>
            {authorized.length > 1 && (
              <label className="field">
                <span>Equipo autorizado</span>
                <select className="input" value={device?.id} onChange={(e) => setDeviceId(e.target.value)}>
                  {authorized.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.nombre}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <label className="field" style={{ flex: 1, minWidth: 320 }}>
              <span>Carpeta de origen en {device?.nombre} (escríbela o pégala; admite espacios)</span>
              <input
                className="input mono"
                value={ruta}
                onChange={(e) => setRuta(e.target.value)}
                placeholder={
                  device?.sistema !== "windows"
                    ? "/srv/datos"
                    : device.protocolo === "winrm"
                      ? `\\\\${device.direccion}\\Recurso\\Carpeta`
                      : "C:\\Datos\\Compartido"
                }
                spellCheck={false}
              />
              {device?.protocolo === "winrm" && (
                <small>Por SMB: pega la ruta de red (\\IP\Recurso\Carpeta) o una carpeta local que esté compartida. El original solo se lee.</small>
              )}
            </label>
            <button type="submit" className="btn btn-primary" disabled={!ruta.trim() || Boolean(busy)}>
              Listar archivos
            </button>
          </form>
          {busy && (
            <span className="busy-line">
              <NoctisOrbitLoader size={28} label={busy} />
              {busy}
            </span>
          )}
          {error && <ErrorCard message={error} nextStep="Comprueba la ruta exacta (espacios incluidos), que exista y que la cuenta tenga permiso de lectura." />}
          {listing && (
            <>
              <p className="subtle">
                Interpretada en {device?.nombre} como <span className="mono copyable">{listing.rutaAbsoluta}</span>
              </p>
              <table className="noctis-table">
                <thead>
                  <tr>
                    <th>Nombre</th>
                    <th>Tamaño</th>
                    <th aria-label="Acciones" />
                  </tr>
                </thead>
                <tbody>
                  {listing.entradas.length === 0 && (
                    <tr>
                      <td colSpan={3} className="subtle">
                        La carpeta está vacía.
                      </td>
                    </tr>
                  )}
                  {listing.entradas.map((e) => (
                    <tr key={e.nombre}>
                      <td>
                        <span className="file-name">
                          {e.tipo === "carpeta" ? <Folder size={16} color="var(--chalky)" /> : <FileText size={16} />}
                          {e.nombre}
                        </span>
                      </td>
                      <td className="num">{e.bytes == null ? "—" : formatBytes(e.bytes)}</td>
                      <td className="actions">
                        {e.tipo === "archivo" && (
                          <button type="button" className="btn btn-sm btn-primary" disabled={Boolean(busy)} onClick={() => void recover(e.nombre, false)}>
                            Recuperar a Recuperados
                          </button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}
          {report && <TransferReportView title="Recuperación" report={report} />}
        </div>
      )}
      <ConfirmDialog
        open={Boolean(overwrite)}
        title="¿Sobrescribir en Recuperados?"
        message={`${overwrite?.message ?? ""} El original en ${device?.nombre} no se modifica.`}
        confirmText="Sobrescribir copia local"
        danger
        onConfirm={() => {
          const o = overwrite;
          setOverwrite(null);
          if (o) void recover(o.archivo, true);
        }}
        onCancel={() => setOverwrite(null)}
      />
    </article>
  );
}
