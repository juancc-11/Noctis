import { useEffect, useState, type FormEvent } from "react";
import StatusBadge from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import ConfirmDialog from "../common/ConfirmDialog";
import NoctisOrbitLoader from "../brand/NoctisOrbitLoader";
import { api, errorText } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import { formatTime, networkBadge, sessionBadge } from "../../state/status";
import { useConnectLocal } from "../../state/useConnectLocal";
import type { ConnectReport } from "../../types/inventory";

interface Outcome {
  ok: boolean;
  report: ConnectReport | null;
  error: string | null;
  tiempo: number;
}

/** Acciones 4 y 5: conexión autenticada por SSH y cierre controlado. */
export default function ConnectionCard() {
  const { selectedDevice, student, preferences, connections, networkStates, applyConnectReport, refreshConnections, refreshPending } = useNoctis();
  const [usuario, setUsuario] = useState(preferences.usuarioPredeterminado);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState<"conectando" | "desconectando" | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [pendingFingerprint, setPendingFingerprint] = useState<string | null>(null);
  const [confirmForget, setConfirmForget] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const local = useConnectLocal();

  // Al cambiar de equipo se descartan resultados y contraseña escrita.
  useEffect(() => {
    setOutcome(null);
    setPassword("");
    setPendingFingerprint(null);
    setNotice(null);
  }, [selectedDevice?.id]);

  if (!selectedDevice) {
    return (
      <article className="glass-card span-5">
        <div className="card-title">
          <h2>Conexión autenticada</h2>
        </div>
        <div className="empty-state">
          <strong>Ningún equipo seleccionado</strong>
          <span>Registra un equipo y selecciónalo en el inventario.</span>
        </div>
      </article>
    );
  }

  const device = selectedDevice;
  const conn = connections[device.id];
  const blockedReason = !student ? "Crea tu perfil antes de conectar." : null;

  async function connect(acceptFingerprint: string | null) {
    setBusy("conectando");
    setNotice(null);
    try {
      const res = await api.connectDevice(device.id, usuario, password, acceptFingerprint);
      applyConnectReport(device.id, res.resultado);
      setOutcome({ ok: res.estado === "completado", report: res.resultado, error: res.error, tiempo: res.tiempo });
      if (res.resultado?.estadoHuella === "desconocida" && res.resultado.huella) {
        setPendingFingerprint(res.resultado.huella); // la contraseña se conserva hasta decidir
      } else {
        setPassword("");
      }
    } catch (caught) {
      setOutcome({ ok: false, report: null, error: errorText(caught), tiempo: 0 });
      setPassword("");
    } finally {
      setBusy(null);
      void refreshPending();
    }
  }

  async function disconnect() {
    setBusy("desconectando");
    try {
      const res = await api.disconnectDevice(device.id);
      await refreshConnections();
      setOutcome(null);
      setNotice(
        res.estado === "completado" && res.resultado
          ? `Sesión cerrada${res.resultado.sesionCerrada ? " y verificada" : ""}. Consultas canceladas: ${res.resultado.operacionesCanceladas}.`
          : res.error ?? "No se pudo cerrar la sesión.",
      );
    } catch (caught) {
      setNotice(errorText(caught));
    } finally {
      setBusy(null);
      void refreshPending();
    }
  }

  async function forgetFingerprint() {
    setConfirmForget(false);
    const res = await api.forgetHostKey(device.id);
    setNotice(res.estado === "completado" ? "Huella olvidada. Al conectar se pedirá confirmar la nueva." : res.error);
    setOutcome(null);
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    void connect(null);
  }

  const report = outcome?.report;
  const winrm = device.protocolo === "winrm";

  return (
    <article className="glass-card span-5">
      <div className="card-title">
        <h2>Conexión · {device.nombre}</h2>
        <StatusBadge {...sessionBadge(conn)} />
      </div>
      <dl className="kv" style={{ marginBottom: 12 }}>
        <dt>Destino</dt>
        <dd className="mono">
          {device.direccion}:{device.puertoSsh} · {device.sistema === "windows" ? "Windows" : "Linux"} · {winrm ? "WinRM/PSRP" : "SSH"}
        </dd>
        <dt>Red</dt>
        <dd>
          <StatusBadge {...networkBadge(networkStates[device.id])} />
        </dd>
      </dl>

      {conn ? (
        <div className="stack">
          <dl className="kv">
            <dt>Usuario</dt>
            <dd className="mono">{conn.usuario}</dd>
            <dt>Equipo remoto</dt>
            <dd className="mono">{conn.hostnameRemoto || "no disponible"}</dd>
            <dt>Desde</dt>
            <dd>{formatTime(conn.conectadoDesde)}</dd>
            <dt>Protocolo</dt>
            <dd>{conn.protocolo}</dd>
            {conn.huella && (
              <>
                <dt>Huella</dt>
                <dd className="mono subtle copyable" title="Clic para copiar">{conn.huella}</dd>
              </>
            )}
            <dt>Carpeta</dt>
            <dd>
              <StatusBadge text={conn.carpetaLista ? "Preparada y verificada" : "Sin preparar"} tone={conn.carpetaLista ? "success" : "warning"} />
            </dd>
          </dl>
          {!conn.activa && (
            <ErrorCard title="Sesión perdida" message="El equipo dejó de responder o cerró la sesión." nextStep="Desconecta para limpiar la sesión y vuelve a conectar." />
          )}
          {conn.advertencias.length > 0 && (
            <ul className="warning-list">
              {conn.advertencias.map((w) => (
                <li key={w}>{w}</li>
              ))}
            </ul>
          )}
          <div className="form-actions">
            {conn.operacionesEnCurso > 0 && <span className="hint">{conn.operacionesEnCurso} operación(es) en curso se cancelarán.</span>}
            <button type="button" className="btn btn-danger" disabled={busy !== null} onClick={() => void disconnect()}>
              {busy === "desconectando" ? "Cerrando…" : "Desconectar"}
            </button>
          </div>
        </div>
      ) : device.local ? (
        <div className="stack">
          <p className="muted" style={{ margin: 0 }}>
            Este computador se administra con el <strong>puente local de Noctis</strong>: solo escucha en 127.0.0.1 y usa credenciales que existen
            únicamente en memoria. No necesitas usuario, contraseña ni OpenSSH Server.
          </p>
          <div className="form-actions">
            <span className="hint">{blockedReason ?? "Las órdenes se ejecutan con tu cuenta de Windows/Linux actual."}</span>
            {local.busy && <NoctisOrbitLoader size={34} label="Conectando este equipo" />}
            <button type="button" className="btn btn-primary" disabled={Boolean(blockedReason) || local.busy} onClick={() => void local.connectLocal()}>
              {local.busy ? "Conectando…" : "Conectar este equipo"}
            </button>
          </div>
          {local.error && <ErrorCard title="No se pudo conectar este equipo" message={local.error} nextStep="Revisa el mensaje; el puente local no depende de la red ni de OpenSSH." />}
        </div>
      ) : (
        <form onSubmit={submit}>
          <div className="form-grid">
            <label className="field">
              <span>Usuario</span>
              <input
                className="input mono"
                value={usuario}
                onChange={(e) => setUsuario(e.target.value)}
                placeholder={winrm ? "EQUIPO\\usuario" : "usuario"}
                autoComplete="off"
                spellCheck={false}
              />
              {winrm && <small>Cuenta de Windows con el nombre del equipo, p. ej. BOSGAME-SRV\Semestral.</small>}
            </label>
            <label className="field">
              <span>Contraseña</span>
              <input className="input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
            </label>
          </div>
          <div className="form-actions">
            <span className="hint">
              {blockedReason ??
                (winrm
                  ? "PSRP/WinRM con autenticación Negotiate y mensajes cifrados. La contraseña solo se mantiene en memoria."
                  : "La contraseña solo se mantiene en memoria durante la sesión.")}
            </span>
            {busy === "conectando" && <NoctisOrbitLoader size={34} label={`Conectando con ${device.nombre}`} />}
            <button type="submit" className="btn btn-primary" disabled={Boolean(blockedReason) || busy !== null || !usuario.trim() || !password}>
              {busy === "conectando" ? "Conectando…" : "Conectar"}
            </button>
          </div>
        </form>
      )}

      {notice && <p className="form-message ok">{notice}</p>}

      {outcome && (
        <div className="stack" style={{ marginTop: 14 }}>
          {report && (
            <div className="chips" aria-label="Etapas de la conexión">
              <span className={report.red === "disponible" ? "chip chip-ok" : report.red ? "chip chip-err" : "chip chip-info"}>
                Red: {networkBadge(report.red ?? undefined).text}
              </span>
              {report.estadoHuella && (
                <span className={report.estadoHuella === "cambiada" ? "chip chip-err" : report.estadoHuella === "desconocida" ? "chip chip-warn" : "chip chip-ok"}>
                  Huella: {{ conocida: "conocida", nueva_aceptada: "nueva confirmada", desconocida: "sin confirmar", cambiada: "cambió" }[report.estadoHuella]}
                </span>
              )}
              <span className={report.autenticado ? "chip chip-ok" : "chip chip-err"}>Autenticación: {report.autenticado ? "aceptada" : "no completada"}</span>
              {report.autenticado && (
                <span className={report.destinoVerificado ? "chip chip-ok" : "chip chip-warn"}>
                  Destino: {report.destinoVerificado ? "verificado" : "sin verificar"}
                </span>
              )}
            </div>
          )}
          {outcome.ok && report ? (
            <dl className="kv">
              <dt>Equipo remoto</dt>
              <dd className="mono">{report.hostnameRemoto ?? "no disponible"}</dd>
              <dt>Sistema</dt>
              <dd className="mono">{report.sistemaRemoto ?? "no disponible"}</dd>
              <dt>Tiempo</dt>
              <dd>{outcome.tiempo} ms</dd>
            </dl>
          ) : (
            outcome.error &&
            report?.estadoHuella !== "desconocida" && (
              <ErrorCard
                title="No se pudo conectar"
                message={outcome.error}
                nextStep={
                  report?.estadoHuella === "cambiada"
                    ? "Confirma con el responsable del equipo si se reinstaló; solo entonces olvida la huella guardada."
                    : report?.red === "disponible"
                      ? "Revisa el usuario y la contraseña de la cuenta del equipo."
                      : winrm
                        ? "Comprueba la IP, el puerto 5985 y que WinRM esté activo en el equipo."
                        : "Comprueba la IP, el puerto y que el servicio SSH esté activo en el equipo."
                }
                actions={
                  report?.estadoHuella === "cambiada" ? (
                    <button type="button" className="btn btn-sm btn-danger" onClick={() => setConfirmForget(true)}>
                      Olvidar huella guardada
                    </button>
                  ) : undefined
                }
              />
            )
          )}
          {report?.advertencias && report.advertencias.length > 0 && (
            <ul className="warning-list">
              {report.advertencias.map((w) => (
                <li key={w}>{w}</li>
              ))}
            </ul>
          )}
          {report?.instruccionVerificacion && (
            <details className="instructions">
              <summary>Instrucción de verificación ejecutada</summary>
              <pre className="code-block copyable" title="Clic para copiar">{report.instruccionVerificacion}</pre>
            </details>
          )}
        </div>
      )}

      {pendingFingerprint && (
        <div className="dialog-backdrop" role="presentation">
          <section className="glass-card confirm-dialog" role="dialog" aria-modal="true" aria-label="Confirmar huella del servidor">
            <h2>Primera conexión con {device.nombre}</h2>
            <p className="muted">
              Compara esta huella SHA-256 con la del equipo {device.direccion} (te la puede dar su responsable). Si coincide, confírmala: Noctis la recordará y
              rechazará la conexión si alguna vez cambia.
            </p>
            <code className="fingerprint copyable" title="Clic para copiar">{pendingFingerprint}</code>
            <div className="dialog-actions">
              <button
                type="button"
                className="btn btn-ghost"
                onClick={() => {
                  setPendingFingerprint(null);
                  setPassword("");
                }}
              >
                Cancelar
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => {
                  const fp = pendingFingerprint;
                  setPendingFingerprint(null);
                  void connect(fp);
                }}
              >
                La huella coincide, conectar
              </button>
            </div>
          </section>
        </div>
      )}

      <ConfirmDialog
        open={confirmForget}
        title="Olvidar huella guardada"
        message={`Se borrará la huella conocida de ${device.nombre}. Hazlo solo si sabes que el equipo cambió de clave (por ejemplo, tras reinstalarlo).`}
        confirmText="Olvidar huella"
        danger
        onConfirm={() => void forgetFingerprint()}
        onCancel={() => setConfirmForget(false)}
      />
    </article>
  );
}
