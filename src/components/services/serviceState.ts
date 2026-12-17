import type { StatusTone } from "../common/StatusBadge";
import type { ServiceState } from "../../types/network";

export const SERVICE_STATE: Record<ServiceState, { text: string; tone: StatusTone }> = {
  activo: { text: "Activo", tone: "success" },
  detenido: { text: "Detenido", tone: "neutral" },
  fallido: { text: "Fallido", tone: "error" },
  iniciando: { text: "Iniciando", tone: "info" },
  deteniendo: { text: "Deteniendo", tone: "info" },
  pausado: { text: "Pausado", tone: "warning" },
  no_existe: { text: "No existe", tone: "error" },
  desconocido: { text: "Desconocido", tone: "warning" },
};
