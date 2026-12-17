import { useState } from "react";
import { formatClock, formatPercent } from "../../state/format";

interface Point {
  fecha: string;
  valor: number;
}

const W = 560;
const H = 150;
const PAD = { top: 10, right: 12, bottom: 22, left: 36 };

/**
 * Historial de muestras reales de CPU (serie única: el título la nombra, sin leyenda).
 * Línea de 2 px, relleno tenue, rejilla recesiva y cruz con tooltip al pasar el mouse.
 */
export default function CpuHistoryChart({ points }: { points: Point[] }) {
  const [hover, setHover] = useState<number | null>(null);
  if (points.length < 2) {
    return <p className="subtle">El historial aparece a partir de la segunda medición (actualiza o activa el modo automático).</p>;
  }
  const innerW = W - PAD.left - PAD.right;
  const innerH = H - PAD.top - PAD.bottom;
  const x = (i: number) => PAD.left + (i / (points.length - 1)) * innerW;
  const y = (v: number) => PAD.top + innerH - (Math.min(100, Math.max(0, v)) / 100) * innerH;
  const line = points.map((p, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(p.valor).toFixed(1)}`).join(" ");
  const area = `${line} L${x(points.length - 1).toFixed(1)},${y(0)} L${x(0).toFixed(1)},${y(0)} Z`;
  const last = points.length - 1;
  const h = hover ?? null;

  function onMove(event: React.MouseEvent<SVGSVGElement>) {
    const rect = event.currentTarget.getBoundingClientRect();
    const px = ((event.clientX - rect.left) / rect.width) * W;
    const i = Math.round(((px - PAD.left) / innerW) * (points.length - 1));
    setHover(Math.min(last, Math.max(0, i)));
  }

  return (
    <div className="chart-wrap">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        className="cpu-chart"
        role="img"
        aria-label={`Historial de uso de CPU: ${points.length} muestras, la última ${formatPercent(points[last].valor)}`}
        onMouseMove={onMove}
        onMouseLeave={() => setHover(null)}
      >
        {[0, 25, 50, 75, 100].map((t) => (
          <g key={t}>
            <line x1={PAD.left} x2={W - PAD.right} y1={y(t)} y2={y(t)} className="chart-grid" />
            <text x={PAD.left - 6} y={y(t) + 4} className="chart-tick" textAnchor="end">
              {t}%
            </text>
          </g>
        ))}
        <text x={PAD.left} y={H - 4} className="chart-tick">
          {formatClock(points[0].fecha)}
        </text>
        <text x={W - PAD.right} y={H - 4} className="chart-tick" textAnchor="end">
          {formatClock(points[last].fecha)}
        </text>
        <path d={area} className="chart-area" />
        <path d={line} className="chart-line" />
        <circle cx={x(last)} cy={y(points[last].valor)} r={4} className="chart-dot" />
        {h !== null && (
          <g>
            <line x1={x(h)} x2={x(h)} y1={PAD.top} y2={PAD.top + innerH} className="chart-crosshair" />
            <circle cx={x(h)} cy={y(points[h].valor)} r={5} className="chart-dot" />
          </g>
        )}
      </svg>
      {h !== null && (
        <div className="chart-tooltip" style={{ left: `${(x(h) / W) * 100}%` }}>
          <strong>{formatPercent(points[h].valor)}</strong>
          <span>{formatClock(points[h].fecha)}</span>
        </div>
      )}
    </div>
  );
}
