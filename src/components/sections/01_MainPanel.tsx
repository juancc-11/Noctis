import SectionScaffold from "../common/SectionScaffold";
import StatusBadge from "../common/StatusBadge";
import ResourceSummary from "../monitoring/ResourceSummary";
import { useNoctis } from "../../state/NoctisContext";
import { networkBadge, sessionBadge } from "../../state/status";

function seconds(ms: number): string {
  return `${(ms / 1000).toLocaleString("es", { maximumFractionDigits: 1 })} s`;
}

export default function MainPanel() {
  const { summary, devices, preferences, connections, networkStates, selectedDevice, selectDevice } = useNoctis();

  return (
    <SectionScaffold index={0}>
      <ResourceSummary />
      <article className="glass-card span-4">
        <div className="card-title">
          <h2>Inventario local</h2>
          <StatusBadge
            text={summary.inventarioValido ? "Válido" : "Archivo no válido"}
            tone={summary.inventarioValido ? "success" : "error"}
          />
        </div>
        <div className="kpi-value">{devices.length}</div>
        <div className="kpi-caption">equipo(s) registrados</div>
      </article>

      <article className="glass-card span-4">
        <div className="card-title">
          <h2>Tiempos configurados</h2>
        </div>
        <ul className="data-list">
          <li><span className="label">Espera de conexión</span><strong>{seconds(preferences.timeoutConexionMs)}</strong></li>
          <li><span className="label">Espera de operación</span><strong>{seconds(preferences.timeoutOperacionMs)}</strong></li>
          <li><span className="label">Intervalo de monitoreo</span><strong>{seconds(preferences.intervaloMonitoreoMs)}</strong></li>
        </ul>
      </article>

      <article className="glass-card span-4">
        <div className="card-title">
          <h2>Alertas</h2>
          <StatusBadge
            text={summary.advertencias.length === 0 ? "Sin alertas" : `${summary.advertencias.length} alerta(s)`}
            tone={summary.advertencias.length === 0 ? "success" : "warning"}
          />
        </div>
        {summary.advertencias.length === 0 ? (
          <p className="subtle">La inicialización terminó sin advertencias.</p>
        ) : (
          <ul className="data-list">
            {summary.advertencias.map((warning) => (
              <li key={warning}>{warning}</li>
            ))}
          </ul>
        )}
      </article>

      <article className="glass-card is-table span-7">
        <div className="card-title">
          <h2>Tus equipos</h2>
          <span className="hint">Inventario · Red · Sesión</span>
        </div>
        {devices.length === 0 ? (
          <div className="empty-state">
            <strong>No hay equipos registrados</strong>
            <span>Regístralos en la sección Equipos y conexiones.</span>
          </div>
        ) : (
          <table className="noctis-table">
            <thead>
              <tr><th>Equipo</th><th>IP</th><th>Sistema</th><th>Red</th><th>Sesión</th></tr>
            </thead>
            <tbody>
              {devices.map((device) => (
                <tr
                  key={device.id}
                  className={selectedDevice?.id === device.id ? "is-selectable is-selected" : "is-selectable"}
                  onClick={() => selectDevice(device.id)}
                >
                  <td>{device.nombre}</td>
                  <td className="mono">{device.direccion}</td>
                  <td>{device.sistema === "windows" ? "Windows" : "Linux"}</td>
                  <td><StatusBadge {...networkBadge(networkStates[device.id])} /></td>
                  <td><StatusBadge {...sessionBadge(connections[device.id])} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </article>

      <article className="glass-card span-5">
        <div className="card-title">
          <h2>Almacenamiento local de Noctis</h2>
        </div>
        <p className="subtle">Carpeta de datos (inventario y preferencias, sin contraseñas):</p>
        <code className="path-value copyable" title="Clic para copiar">{summary.carpetaDatos}</code>
        <p className="subtle" style={{ marginTop: 12 }}>Carpeta de trabajo en este computador:</p>
        <code className="path-value copyable" title="Clic para copiar">{preferences.carpetaLocal ?? "Sin configurar"}</code>
      </article>
    </SectionScaffold>
  );
}
