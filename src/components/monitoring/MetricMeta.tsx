import { useEffect, useState } from "react";
import StatusBadge from "../common/StatusBadge";
import { formatAge, formatClock, isStale } from "../../state/format";
import { useNoctis } from "../../state/NoctisContext";

/** Momento real de la consulta y marca de dato desactualizado. */
export default function MetricMeta({ fecha }: { fecha: string | undefined }) {
  const { preferences } = useNoctis();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(t);
  }, []);
  if (!fecha) return <StatusBadge text="Sin datos" tone="neutral" />;
  const stale = isStale(fecha, preferences.intervaloMonitoreoMs, now);
  return (
    <span className="metric-meta" title={new Date(fecha).toLocaleString("es")}>
      <span className="subtle">
        {formatClock(fecha)} · {formatAge(fecha, now)}
      </span>
      <StatusBadge text={stale ? "Desactualizado" : "Actualizado"} tone={stale ? "warning" : "success"} />
    </span>
  );
}
