import { useEffect, useState, useSyncExternalStore } from "react";
import NoctisEmblem from "../brand/NoctisEmblem";
import NoctisLoadingBar from "../common/NoctisLoadingBar";
import StatusBadge, { type StatusTone } from "../common/StatusBadge";
import ErrorCard from "../common/ErrorCard";
import {
  getInitSnapshot,
  retryInitialization,
  startInitialization,
  subscribeInit,
} from "../../services/initStore";
import type { InitSummary, PhaseState } from "../../types/init";

const PHASE_BADGE: Record<PhaseState, { text: string; tone: StatusTone }> = {
  en_curso: { text: "En curso", tone: "info" },
  completada: { text: "Lista", tone: "success" },
  advertencia: { text: "Advertencia", tone: "warning" },
  fallida: { text: "Falló", tone: "error" },
};

interface SplashScreenProps {
  onReady: (summary: InitSummary) => void;
}

/** Pantalla de arranque: avanza solo con los eventos reales `app://init-progress`. */
export default function SplashScreen({ onReady }: SplashScreenProps) {
  const snap = useSyncExternalStore(subscribeInit, getInitSnapshot);
  const [leaving, setLeaving] = useState(false);

  useEffect(() => {
    void startInitialization();
  }, []);

  const summary = snap.result?.estado === "completado" ? snap.result.resultado : null;

  useEffect(() => {
    if (!summary) return;
    setLeaving(true);
    const timer = window.setTimeout(() => onReady(summary), 420); // duración del fundido CSS
    return () => window.clearTimeout(timer);
  }, [summary, onReady]);

  const current = snap.current;
  const status = snap.failure ? "error" : summary ? "completed" : "running";

  return (
    <div className={leaving ? "splash is-leaving" : "splash"} aria-busy={!summary && !snap.failure}>
      <div className="splash-panel">
        <NoctisEmblem size={132} glow={!snap.failure} />
        <h1 className="splash-title">NOCTIS</h1>
        <p className="splash-subtitle">Diagnóstico y administración remota en LAN</p>

        <NoctisLoadingBar
          mode="determinate"
          percent={summary ? 100 : current?.percent ?? 0}
          phaseLabel={current ? current.etiqueta : "Iniciando backend"}
          status={status}
        />

        {snap.phases.length > 0 && (
          <ul className="splash-phases">
            {snap.phases.map((phase) => (
              <li key={phase.fase}>
                <span>
                  {phase.fase}. {phase.etiqueta}
                </span>
                <StatusBadge {...PHASE_BADGE[phase.estado]} />
              </li>
            ))}
          </ul>
        )}

        {snap.failure && (
          <ErrorCard
            title="No se pudo iniciar Noctis"
            message={snap.failure}
            nextStep="Corrige la causa indicada y vuelve a intentarlo."
            actions={
              <button type="button" className="btn btn-primary" onClick={() => void retryInitialization()}>
                Reintentar
              </button>
            }
          />
        )}
      </div>
    </div>
  );
}
