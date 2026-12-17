// Traducción de estados a texto + tono (nunca solo color).
import type { StatusTone } from "../components/common/StatusBadge";
import type { ConnectionInfo, NetworkState } from "../types/inventory";

export interface BadgeInfo {
  text: string;
  tone: StatusTone;
}

export function networkBadge(state: NetworkState | undefined): BadgeInfo {
  switch (state) {
    case "disponible":
      return { text: "Disponible", tone: "success" };
    case "rechazado":
      return { text: "Conexión rechazada", tone: "error" };
    case "sin_respuesta":
      return { text: "Sin respuesta", tone: "warning" };
    case "inalcanzable":
      return { text: "Inalcanzable", tone: "error" };
    default:
      return { text: "Sin comprobar", tone: "neutral" };
  }
}

export function sessionBadge(conn: ConnectionInfo | undefined): BadgeInfo {
  if (!conn) return { text: "Sin sesión", tone: "neutral" };
  if (!conn.activa) return { text: "Sesión perdida", tone: "warning" };
  return { text: "Autenticado", tone: "success" };
}

export function inventoryBadge(registered: boolean): BadgeInfo {
  return registered ? { text: "Registrado", tone: "success" } : { text: "Sin equipo", tone: "neutral" };
}

export function formatTime(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString("es", { dateStyle: "short", timeStyle: "medium" });
}
