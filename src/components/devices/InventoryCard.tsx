import { useState, type FormEvent } from "react";
import StatusBadge from "../common/StatusBadge";
import ConfirmDialog from "../common/ConfirmDialog";
import { api, errorText } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import { useConnectLocal } from "../../state/useConnectLocal";
import { networkBadge, sessionBadge } from "../../state/status";
import type { Device, DeviceInput, Platform, Protocolo } from "../../types/inventory";

const EMPTY: DeviceInput = { id: null, nombre: "", direccion: "", sistema: "linux", descripcion: "", puertoSsh: 22, protocolo: "ssh", serviciosAutorizados: [], recuperacionAutorizada: false };
const SUGGESTIONS: Record<string, Platform> = { BOSGAME: "windows", "BOSGAME-SRV": "windows", raspi01: "linux", raspi02: "linux", raspi03: "linux" };
const DEFAULT_PORT: Record<Protocolo, number> = { ssh: 22, winrm: 5985 };

/** Etiqueta corta del protocolo de administración. */
function protocolLabel(p: Protocolo | undefined): string {
  return p === "winrm" ? "WinRM + SMB" : "SSH";
}

/** Cambia el protocolo y, si el puerto era el predeterminado del anterior, usa el del nuevo. */
function withProtocol(form: DeviceInput, protocolo: Protocolo): DeviceInput {
  const port = form.puertoSsh === DEFAULT_PORT[form.protocolo] ? DEFAULT_PORT[protocolo] : form.puertoSsh;
  return { ...form, protocolo, puertoSsh: port };
}

/** Acción 3: registrar o actualizar equipos del laboratorio. */
export default function InventoryCard() {
  const { devices, setDevices, selectedDevice, selectDevice, connections, networkStates, student } = useNoctis();
  const local = useConnectLocal();
  const localDevice = devices.find((d) => d.local);
  const [form, setForm] = useState<DeviceInput | null>(null);
  const [systemTouched, setSystemTouched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [toDelete, setToDelete] = useState<Device | null>(null);
  const [servicesText, setServicesText] = useState("");

  function startNew() {
    setForm({ ...EMPTY });
    setServicesText("");
    setSystemTouched(false);
    setMessage(null);
  }

  function startEdit(device: Device) {
    setForm({ ...device, protocolo: device.protocolo ?? "ssh" });
    setServicesText(device.serviciosAutorizados.join(", "));
    setSystemTouched(true);
    setMessage(null);
  }

  function setName(nombre: string) {
    if (!form) return;
    const suggested = Object.entries(SUGGESTIONS).find(([name]) => name.toLowerCase() === nombre.trim().toLowerCase());
    if (!systemTouched && suggested) {
      // Windows sin SSH (p. ej. BOSGAME): WinRM para órdenes y SMB para archivos.
      const next = { ...form, nombre, sistema: suggested[1] };
      setForm(withProtocol(next, suggested[1] === "windows" ? "winrm" : "ssh"));
    } else {
      setForm({ ...form, nombre });
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!form) return;
    setBusy(true);
    setMessage(null);
    try {
      const serviciosAutorizados = servicesText.split(",").map((s) => s.trim()).filter(Boolean);
      const res = await api.saveDevice({ ...form, serviciosAutorizados });
      if (res.estado === "completado" && res.resultado) {
        setDevices(res.resultado);
        const saved = res.resultado.find((d) => d.nombre === form.nombre.trim());
        if (saved) selectDevice(saved.id);
        setMessage({ ok: true, text: `${form.id ? "Equipo actualizado" : "Equipo registrado"}: ${res.destino}.` });
        setForm(null);
      } else {
        setMessage({ ok: false, text: res.error ?? "No se pudo guardar el equipo." });
      }
    } catch (caught) {
      setMessage({ ok: false, text: errorText(caught) });
    } finally {
      setBusy(false);
    }
  }

  async function confirmDelete() {
    if (!toDelete) return;
    const target = toDelete;
    setToDelete(null);
    try {
      const res = await api.deleteDevice(target.id);
      if (res.estado === "completado" && res.resultado) {
        setDevices(res.resultado);
        setMessage({ ok: true, text: `Equipo eliminado: ${target.nombre}.` });
      } else {
        setMessage({ ok: false, text: res.error ?? "No se pudo eliminar." });
      }
    } catch (caught) {
      setMessage({ ok: false, text: errorText(caught) });
    }
  }

  return (
    <article className="glass-card is-table span-7">
      <div className="card-title">
        <h2>Inventario de equipos</h2>
        <span className="input-row" style={{ flex: "none", alignItems: "center" }}>
          <StatusBadge text={`${devices.length} registrado(s)`} tone={devices.length ? "success" : "neutral"} />
          {!form && !(localDevice && connections[localDevice.id]?.activa) && (
            <button
              type="button"
              className="btn btn-sm"
              disabled={!student || local.busy}
              title={student ? "Administrar este computador con el puente local de Noctis (sin OpenSSH Server)" : "Crea tu perfil primero"}
              onClick={() => void local.connectLocal()}
            >
              {local.busy ? "Conectando…" : "Usar este equipo"}
            </button>
          )}
          {!form && (
            <button type="button" className="btn btn-sm btn-primary" onClick={startNew}>
              Registrar equipo
            </button>
          )}
        </span>
      </div>

      {form && (
        <form onSubmit={submit} className="glass-card" style={{ marginBottom: 14 }}>
          <div className="form-grid">
            <label className="field">
              <span>Nombre del equipo</span>
              <input className="input" list="noctis-device-names" value={form.nombre} onChange={(e) => setName(e.target.value)} placeholder="servidor01" maxLength={32} autoComplete="off" />
              <datalist id="noctis-device-names">
                {Object.keys(SUGGESTIONS).map((n) => (
                  <option key={n} value={n} />
                ))}
              </datalist>
            </label>
            <label className="field">
              <span>Dirección IP o nombre de host</span>
              <input className="input mono" value={form.direccion} onChange={(e) => setForm({ ...form, direccion: e.target.value })} placeholder="192.168.1.11" autoComplete="off" spellCheck={false} />
            </label>
            <label className="field">
              <span>Sistema</span>
              <select
                className="input"
                value={form.sistema}
                onChange={(e) => {
                  setSystemTouched(true);
                  const sistema = e.target.value as Platform;
                  const next = { ...form, sistema };
                  // Linux siempre por SSH; Windows propone WinRM (se puede cambiar a SSH si tiene OpenSSH).
                  setForm(withProtocol(next, sistema === "linux" ? "ssh" : form.sistema === "windows" ? form.protocolo : "winrm"));
                }}
              >
                <option value="windows">Windows</option>
                <option value="linux">Linux</option>
              </select>
            </label>
            <label className="field">
              <span>Conexión</span>
              <select
                className="input"
                value={form.protocolo}
                disabled={form.sistema === "linux"}
                title={form.sistema === "linux" ? "Los equipos Linux se administran por SSH" : undefined}
                onChange={(e) => setForm(withProtocol(form, e.target.value as Protocolo))}
              >
                <option value="ssh">SSH (órdenes y SFTP)</option>
                {form.sistema === "windows" && <option value="winrm">WinRM/PSRP + SMB</option>}
              </select>
            </label>
            <label className="field">
              <span>Puerto {form.protocolo === "winrm" ? "WinRM" : "SSH"}</span>
              <input className="input" type="number" min={1} max={65535} value={form.puertoSsh} onChange={(e) => setForm({ ...form, puertoSsh: Number(e.target.value) })} />
            </label>
            <label className="field full">
              <span>Servicios que Noctis puede controlar (separados por coma)</span>
              <input className="input mono" value={servicesText} onChange={(e) => setServicesText(e.target.value)} placeholder={form.sistema === "windows" ? "SemestralTCP" : "semestral-tcp.service"} spellCheck={false} />
              <small>Solo estos servicios podrán iniciarse, detenerse o reiniciarse. SSH, WinRM y los servicios de red nunca se autorizan.</small>
            </label>
            <label className="toggle full">
              <input type="checkbox" checked={form.recuperacionAutorizada} onChange={(e) => setForm({ ...form, recuperacionAutorizada: e.target.checked })} />
              <span>Permitir recuperar archivos desde otras carpetas de este equipo</span>
            </label>
            <label className="field full">
              <span>Descripción</span>
              <input className="input" value={form.descripcion} onChange={(e) => setForm({ ...form, descripcion: e.target.value })} placeholder="Servidor de archivos de la oficina" maxLength={120} />
            </label>
          </div>
          <div className="form-actions">
            <span className="hint">Las contraseñas nunca se guardan en el inventario.</span>
            <button type="button" className="btn btn-ghost" onClick={() => setForm(null)}>
              Cancelar
            </button>
            <button type="submit" className="btn btn-primary" disabled={busy || !form.nombre.trim() || !form.direccion.trim()}>
              {busy ? "Guardando…" : form.id ? "Guardar cambios" : "Registrar"}
            </button>
          </div>
        </form>
      )}

      {devices.length === 0 ? (
        <div className="empty-state">
          <strong>No hay equipos registrados</strong>
          <span>Registra los equipos con el formulario de esta sección.</span>
        </div>
      ) : (
        <div className="table-scroll">
          <table className="noctis-table">
            <thead>
              <tr>
                <th>Equipo</th>
                <th>Dirección</th>
                <th>Sistema</th>
                <th>Red</th>
                <th>Sesión</th>
                <th aria-label="Acciones" />
              </tr>
            </thead>
            <tbody>
              {devices.map((device) => {
                const conn = connections[device.id];
                const selected = selectedDevice?.id === device.id;
                return (
                  <tr
                    key={device.id}
                    className={selected ? "is-selectable is-selected" : "is-selectable"}
                    onClick={() => selectDevice(device.id)}
                    aria-selected={selected}
                  >
                    <td>
                      <strong>{device.nombre}</strong>
                      {device.descripcion && <div className="subtle">{device.descripcion}</div>}
                      {device.local && (
                        <span className="tag" style={{ marginTop: 4 }} title="Administrado mediante el puente local de Noctis (127.0.0.1)">
                          Este equipo
                        </span>
                      )}
                      {device.recuperacionAutorizada && (
                        <span className="tag" style={{ marginTop: 4 }} title="Permite recuperar archivos desde otras carpetas">
                          Recuperación
                        </span>
                      )}
                      {device.serviciosAutorizados.length > 0 && (
                        <div className="chips" style={{ marginTop: 4 }}>
                          {device.serviciosAutorizados.map((s) => (
                            <span className="tag" key={s} title="Servicio de práctica autorizado">
                              {s}
                            </span>
                          ))}
                        </div>
                      )}
                    </td>
                    <td className="mono">
                      {device.direccion}:{device.puertoSsh}
                    </td>
                    <td>
                      {device.sistema === "windows" ? "Windows" : "Linux"}
                      <div className="subtle">{protocolLabel(device.protocolo)}</div>
                    </td>
                    <td>
                      <StatusBadge {...networkBadge(networkStates[device.id])} />
                    </td>
                    <td>
                      <StatusBadge {...sessionBadge(conn)} />
                    </td>
                    <td className="actions" onClick={(e) => e.stopPropagation()}>
                      <button type="button" className="btn btn-sm" disabled={Boolean(conn)} title={conn ? "Desconecta para editar" : undefined} onClick={() => startEdit(device)}>
                        Editar
                      </button>
                      <button type="button" className="btn btn-sm btn-danger" disabled={Boolean(conn)} title={conn ? "Desconecta para eliminar" : undefined} onClick={() => setToDelete(device)}>
                        Eliminar
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {message && <p className={message.ok ? "form-message ok" : "form-message err"}>{message.text}</p>}
      {local.error && <p className="form-message err">{local.error}</p>}

      <ConfirmDialog
        open={Boolean(toDelete)}
        title="Eliminar equipo del inventario"
        message={`Se eliminará «${toDelete?.nombre}» del inventario local. No se modifica nada en el equipo remoto.`}
        confirmText="Eliminar"
        danger
        onConfirm={() => void confirmDelete()}
        onCancel={() => setToDelete(null)}
      />
    </article>
  );
}
