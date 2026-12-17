// Formato de unidades: siempre binarias (1 KiB = 1024 B) y rotuladas como tales.
const UNITS = ["B", "KiB", "MiB", "GiB", "TiB"];

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes)) return "No disponible";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 ? 0 : value < 10 ? 2 : 1;
  return `${value.toLocaleString("es", { maximumFractionDigits: digits, minimumFractionDigits: digits })} ${UNITS[unit]}`;
}

export function formatPercent(value: number | null | undefined, digits = 1): string {
  if (value == null || !Number.isFinite(value)) return "No disponible";
  return `${value.toLocaleString("es", { maximumFractionDigits: digits, minimumFractionDigits: digits })} %`;
}

/** Porcentaje usado sin dividir entre cero. */
export function ratio(used: number, total: number): number | null {
  return total > 0 ? (used / total) * 100 : null;
}

export function formatClock(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function formatAge(iso: string, now: number): string {
  const seconds = Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000));
  if (seconds < 60) return `hace ${seconds} s`;
  const minutes = Math.round(seconds / 60);
  return minutes < 60 ? `hace ${minutes} min` : `hace ${Math.round(minutes / 60)} h`;
}

/** Un dato está desactualizado si supera 3 intervalos de monitoreo (mínimo 1 minuto). */
export function isStale(iso: string, intervalMs: number, now: number): boolean {
  return now - new Date(iso).getTime() > Math.max(3 * intervalMs, 60_000);
}

export function newOpId(): string {
  return crypto.randomUUID();
}

/** Velocidad en MiB/s (bytes ÷ 1 048 576), rotulada como tal. */
export function formatSpeed(bps: number | null | undefined): string {
  if (bps == null || !Number.isFinite(bps)) return "calculando…";
  return `${(bps / 1_048_576).toLocaleString("es", { maximumFractionDigits: 2, minimumFractionDigits: 2 })} MiB/s`;
}

export function formatDuration(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return "calculando…";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const s = ms / 1000;
  if (s < 60) return `${s.toLocaleString("es", { maximumFractionDigits: 1 })} s`;
  return `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
}
