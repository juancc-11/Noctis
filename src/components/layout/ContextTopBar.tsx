import NoctisEmblem from "../brand/NoctisEmblem";
import { SparkStar } from "../brand/BeetleGlyph";
import StatusBadge from "../common/StatusBadge";
import { useNoctis } from "../../state/NoctisContext";
import { inventoryBadge, networkBadge, sessionBadge } from "../../state/status";
import { useQuickDiag } from "../../state/QuickDiagContext";

/** Barra de contexto fija: estudiante, equipo, IP y los tres estados diferenciados. */
/** Estrellas fijas (posición, tamaño y ritmo) que titilan dentro del cristal; puramente decorativas. */
const STARS: { x: number; y: number; s: number; d: number; t: number; spark?: boolean }[] = [
  { x: 4, y: 22, s: 2, d: 0, t: 3.4 },
  { x: 9, y: 70, s: 7, d: 1.2, t: 4.6, spark: true },
  { x: 15, y: 35, s: 2, d: 2.1, t: 3.1 },
  { x: 21, y: 78, s: 1.5, d: 0.6, t: 2.8 },
  { x: 27, y: 18, s: 6, d: 2.8, t: 5.2, spark: true },
  { x: 33, y: 60, s: 2, d: 1.7, t: 3.6 },
  { x: 39, y: 28, s: 1.5, d: 3.3, t: 2.9 },
  { x: 45, y: 82, s: 2.5, d: 0.3, t: 4.1 },
  { x: 51, y: 15, s: 8, d: 1.9, t: 5.8, spark: true },
  { x: 57, y: 66, s: 1.5, d: 2.6, t: 3.2 },
  { x: 63, y: 30, s: 2, d: 0.9, t: 3.8 },
  { x: 69, y: 75, s: 6, d: 3.6, t: 4.9, spark: true },
  { x: 75, y: 20, s: 2, d: 1.4, t: 3.0 },
  { x: 81, y: 58, s: 1.5, d: 2.3, t: 2.7 },
  { x: 87, y: 26, s: 7, d: 0.5, t: 5.4, spark: true },
  { x: 93, y: 72, s: 2, d: 3.0, t: 3.5 },
  { x: 97, y: 40, s: 1.5, d: 1.1, t: 3.3 },
];

function TopbarStars() {
  return (
    <span className="topbar-stars" aria-hidden="true">
      {STARS.map((st, i) => (
        <span
          key={i}
          className={st.spark ? "tb-star is-spark" : "tb-star"}
          style={{ left: `${st.x}%`, top: `${st.y}%`, width: st.s, height: st.s, animationDelay: `${st.d}s`, animationDuration: `${st.t}s` }}
        >
          {st.spark && <SparkStar />}
        </span>
      ))}
      <span className="tb-shooting" />
    </span>
  );
}

export default function ContextTopBar() {
  const { student, selectedDevice, devices, connections, networkStates, pendingCount } = useNoctis();
  const conn = selectedDevice ? connections[selectedDevice.id] : undefined;
  const quickDiag = useQuickDiag();
  const anyAuthenticated = Object.values(connections).some((c) => c.activa);

  // Diagnóstico rápido: red de todos los equipos y recursos de los que tienen sesión.
  const disabledReason = !student
    ? "Crea tu perfil en Equipos y conexiones"
    : devices.length === 0
      ? "Registra al menos un equipo"
      : null;
  const hint = disabledReason ?? (anyAuthenticated ? "Red de todos los equipos y recursos de los conectados" : "Red de todos los equipos (conéctate para ver recursos)");

  const inventory = inventoryBadge(Boolean(selectedDevice));
  const network = networkBadge(selectedDevice ? networkStates[selectedDevice.id] : undefined);
  const sessionState = sessionBadge(conn);

  return (
    <header
      className="context-topbar"
      onMouseMove={(e) => {
        // Posición del puntero para la lente del cristal líquido.
        const rect = e.currentTarget.getBoundingClientRect();
        e.currentTarget.style.setProperty("--mx", `${e.clientX - rect.left}px`);
        e.currentTarget.style.setProperty("--my", `${e.clientY - rect.top}px`);
      }}
    >
      <span className="liquid-lens" aria-hidden="true" />
      <TopbarStars />
      <div className="topbar-brand">
        <NoctisEmblem size={34} />
        <strong>NOCTIS</strong>
      </div>

      <div className="context-fields">
        <div className="context-field">
          <span>Operador</span>
          <strong className={student ? undefined : "is-missing"} title={student ? `${student.nombreCompleto} · ${student.grupo}` : undefined}>
            {student ? student.id : "Sin identificar"}
          </strong>
        </div>
        <div className="context-field">
          <span>Equipo</span>
          <strong className={selectedDevice ? undefined : "is-missing"}>
            {selectedDevice ? selectedDevice.nombre : "Ninguno seleccionado"}
          </strong>
        </div>
        <div className="context-field">
          <span>IP</span>
          <strong className="mono">{selectedDevice ? selectedDevice.direccion : "—"}</strong>
        </div>
        <div className="context-field">
          <span>Usuario</span>
          <strong className={conn ? "mono" : "is-missing"} title={conn ? `Sesión ${conn.protocolo}` : undefined}>
            {conn ? conn.usuario : "Sin sesión"}
          </strong>
        </div>
        <div className="context-badges">
          <StatusBadge label="Inventario" {...inventory} />
          <StatusBadge label="Red" {...network} />
          <StatusBadge label="Sesión" {...sessionState} />
          {pendingCount > 0 && <StatusBadge text={`Evidencia pendiente (${pendingCount})`} tone="warning" />}
        </div>
      </div>

      <div className="topbar-actions">
        <button
          type="button"
          className="btn btn-primary"
          disabled={Boolean(disabledReason) || quickDiag.running}
          title={hint}
          onClick={() => void quickDiag.start()}
        >
          {quickDiag.running ? "Diagnosticando…" : "Diagnóstico rápido"}
        </button>
      </div>
    </header>
  );
}
