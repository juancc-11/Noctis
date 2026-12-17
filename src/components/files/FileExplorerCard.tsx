import { useCallback, useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Folder, FileText, Link2 } from "lucide-react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import ConfirmDialog from "../common/ConfirmDialog";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import TransferReportView from "./TransferReportView";
import { api, errorText } from "../../services/api";
import { formatBytes, newOpId } from "../../state/format";
import { formatTime } from "../../state/status";
import type { Device } from "../../types/inventory";
import type { CopyReport, FolderEntry, FolderListing, TransferReport } from "../../types/files";

const join = (base: string, name: string) => (base ? `${base}/${name}` : name);
const copyName = (name: string) => {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? `${name.slice(0, dot)} (copia 1)${name.slice(dot)}` : `${name} (copia 1)`;
};

interface Pending {
  kind: "subir" | "bajar";
  run: (overwrite: boolean) => Promise<void>;
  message: string;
}

/** Acciones 20 a 24: explorar, crear subcarpeta, enviar, descargar y copiar dentro del espacio del estudiante. */
export default function FileExplorerCard({ device, disabledReason, onPathChange }: { device: Device; disabledReason: string | null; onPathChange: (path: string) => void }) {
  const [path, setPath] = useState("");
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [newFolder, setNewFolder] = useState("");
  const [transfer, setTransfer] = useState<{ title: string; report: TransferReport } | null>(null);
  const [copy, setCopy] = useState<{ entry: FolderEntry; name: string; report: CopyReport | null } | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);

  const load = useCallback(
    async (target: string) => {
      setBusy("Leyendo carpeta…");
      setError(null);
      try {
        const res = await api.listFolder(device.id, target);
        if (res.resultado) {
          setListing(res.resultado);
          setPath(res.resultado.ruta);
          onPathChange(res.resultado.ruta);
        } else setError(res.error);
      } catch (caught) {
        setError(errorText(caught));
      } finally {
        setBusy(null);
      }
    },
    [device.id, onPathChange],
  );

  useEffect(() => {
    if (!disabledReason) void load("");
  }, [disabledReason, load]);

  async function createFolder() {
    setBusy("Creando carpeta…");
    setMessage(null);
    setError(null);
    try {
      const res = await api.createFolder(device.id, path, newFolder);
      if (res.resultado) {
        setMessage(res.resultado.existia ? `«${newFolder}» ya existía: no se modificó nada.` : `Carpeta creada y verificada: ${res.resultado.rutaAbsoluta}`);
        setNewFolder("");
        await load(path);
      } else setError(res.error);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  async function transferWithConfirm(kind: "subir" | "bajar", call: (overwrite: boolean) => Promise<{ resultado: TransferReport | null; error: string | null }>, title: string) {
    const run = async (overwrite: boolean) => {
      setBusy(kind === "subir" ? "Enviando archivo…" : "Descargando archivo…");
      setError(null);
      try {
        const res = await call(overwrite);
        if (res.resultado?.conflicto) {
          setPending({ kind, run, message: res.error ?? "El destino ya existe." });
          return;
        }
        if (res.resultado) setTransfer({ title, report: res.resultado });
        if (res.error && !res.resultado) setError(res.error);
        if (kind === "subir") await load(path);
      } catch (caught) {
        setError(errorText(caught));
      } finally {
        setBusy(null);
      }
    };
    await run(false);
  }

  async function upload() {
    const local = await open({ multiple: false, directory: false, title: "Archivo a enviar al equipo" });
    if (typeof local !== "string") return;
    await transferWithConfirm("subir", (ow) => api.uploadFile(device.id, newOpId(), local, path, ow), "Envío");
  }

  async function download(entry: FolderEntry) {
    await transferWithConfirm("bajar", (ow) => api.downloadFile(device.id, newOpId(), join(path, entry.nombre), ow), "Descarga");
  }

  async function doCopy() {
    if (!copy) return;
    setBusy("Copiando y verificando…");
    setError(null);
    try {
      const res = await api.copyFile(device.id, join(path, copy.entry.nombre), path, copy.name);
      setCopy({ ...copy, report: res.resultado, name: res.resultado?.sugerencia ?? copy.name });
      if (res.error && !res.resultado?.conflicto) setError(res.error);
      if (res.resultado?.verificado) await load(path);
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  const crumbs = path ? path.split("/") : [];
  return (
    <article className="glass-card is-table span-12">
      <div className="card-title">
        <h2>
          Tus archivos
        </h2>
        {listing && <span className="hint mono copyable" title="Clic para copiar">{listing.rutaAbsoluta}</span>}
      </div>
      {disabledReason ? (
        <div className="empty-state">
          <strong>No disponible</strong>
          <span>{disabledReason}</span>
        </div>
      ) : (
        <div className="stack">
          <div className="card-toolbar" style={{ justifyContent: "space-between", margin: 0 }}>
            <nav className="breadcrumb" aria-label="Ruta actual">
              <button type="button" onClick={() => void load("")}>
                {device.nombre}
              </button>
              {crumbs.map((c, i) => (
                <span key={i} className="file-name">
                  <span className="sep">/</span>
                  <button type="button" onClick={() => void load(crumbs.slice(0, i + 1).join("/"))}>
                    {c}
                  </button>
                </span>
              ))}
            </nav>
            <span className="input-row" style={{ flex: "none", alignItems: "center" }}>
              {busy && (
                <>
                  <NoctisOrbitLoader size={28} label={busy} />
                  <span className="subtle">{busy}</span>
                </>
              )}
              <button type="button" className="btn btn-sm" disabled={Boolean(busy)} onClick={() => void load(path)}>
                Actualizar
              </button>
              <button type="button" className="btn btn-sm btn-primary" disabled={Boolean(busy)} onClick={() => void upload()}>
                Enviar archivo aquí (22)
              </button>
            </span>
          </div>

          {error && <ErrorCard message={error} nextStep="Revisa la ruta, los permisos o la sesión con el equipo." />}
          {message && <p className="form-message ok">{message}</p>}

          {listing && (
            <div className="table-scroll">
              <table className="noctis-table">
                <thead>
                  <tr>
                    <th>Nombre</th>
                    <th>Tipo</th>
                    <th>Tamaño</th>
                    <th>Modificado</th>
                    <th aria-label="Acciones" />
                  </tr>
                </thead>
                <tbody>
                  {listing.entradas.length === 0 && (
                    <tr>
                      <td colSpan={5} className="subtle">
                        Carpeta vacía.
                      </td>
                    </tr>
                  )}
                  {listing.entradas.map((e) => (
                    <tr key={e.nombre}>
                      <td>
                        <span className="file-name">
                          {e.tipo === "carpeta" ? <Folder size={16} color="var(--chalky)" /> : e.tipo === "enlace" ? <Link2 size={16} /> : <FileText size={16} />}
                          {e.tipo === "carpeta" ? (
                            <button type="button" onClick={() => void load(join(path, e.nombre))}>
                              {e.nombre}
                            </button>
                          ) : (
                            e.nombre
                          )}
                        </span>
                      </td>
                      <td>{e.tipo === "enlace" ? <StatusBadge text="Enlace (no se sigue)" tone="warning" /> : e.tipo}</td>
                      <td className="num">{e.bytes == null ? "—" : formatBytes(e.bytes)}</td>
                      <td>{e.modificado ? formatTime(e.modificado) : "—"}</td>
                      <td className="actions">
                        {e.tipo === "archivo" && (
                          <>
                            <button type="button" className="btn btn-sm" disabled={Boolean(busy)} onClick={() => void download(e)}>
                              Descargar (23)
                            </button>
                            <button type="button" className="btn btn-sm" disabled={Boolean(busy)} onClick={() => setCopy({ entry: e, name: copyName(e.nombre), report: null })}>
                              Copiar (24)
                            </button>
                          </>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <p className="subtle" style={{ marginTop: 6 }}>
                {listing.entradas.length} elemento(s) · {formatBytes(listing.totalBytes)} en archivos. La ruta se valida en el equipo: no se puede salir del
                espacio asignado con «..» ni con enlaces.
              </p>
            </div>
          )}

          <div className="input-row" style={{ alignItems: "flex-end" }}>
            <label className="field" style={{ flex: 1 }}>
              <span>Nueva subcarpeta en «{path || "raíz"}» </span>
              <input className="input" value={newFolder} onChange={(e) => setNewFolder(e.target.value)} placeholder="Practica 1" maxLength={200} />
            </label>
            <button type="button" className="btn" disabled={!newFolder.trim() || Boolean(busy)} onClick={() => void createFolder()}>
              Crear carpeta
            </button>
          </div>

          {copy && (
            <div className="result-card">
              <header>
                <h3>Copiar «{copy.entry.nombre}»</h3>
                <button type="button" className="btn btn-sm btn-ghost" onClick={() => setCopy(null)}>
                  Cerrar
                </button>
              </header>
              <div className="input-row" style={{ alignItems: "flex-end" }}>
                <label className="field" style={{ flex: 1 }}>
                  <span>Nombre de la copia en «{path || "raíz"}»</span>
                  <input className="input" value={copy.name} onChange={(e) => setCopy({ ...copy, name: e.target.value })} />
                </label>
                <button type="button" className="btn btn-primary" disabled={!copy.name.trim() || Boolean(busy)} onClick={() => void doCopy()}>
                  Copiar y verificar
                </button>
              </div>
              {copy.report?.conflicto && (
                <p className="form-message err">Ese nombre ya existe. Se propone «{copy.report.sugerencia}»: pulsa de nuevo para usarlo o escribe otro.</p>
              )}
              {copy.report?.verificado && (
                <dl className="kv">
                  <dt>Resultado</dt>
                  <dd>
                    <StatusBadge text="Copia verificada" tone="success" /> <StatusBadge text="Original conservado" tone="success" />
                  </dd>
                  <dt>Copia</dt>
                  <dd className="mono copyable">{copy.report.destino}</dd>
                  <dt>SHA-256</dt>
                  <dd className="hash copyable">{copy.report.sha256Copia}</dd>
                </dl>
              )}
            </div>
          )}

          {transfer && <TransferReportView title={transfer.title} report={transfer.report} />}
        </div>
      )}

      <ConfirmDialog
        open={Boolean(pending)}
        title="¿Sobrescribir el archivo?"
        message={`${pending?.message ?? ""} Se reemplazará solo después de verificar la suma SHA-256 de la nueva copia.`}
        confirmText="Sobrescribir"
        danger
        onConfirm={() => {
          const p = pending;
          setPending(null);
          if (p) void p.run(true);
        }}
        onCancel={() => setPending(null)}
      />
    </article>
  );
}
