import { DIAGNOSTICO_GUIADO } from "./features";
import {
  Activity,
  FileClock,
  FolderSync,
  LayoutDashboard,
  Network,
  Server,
  SquareTerminal,
  Wrench,
  type LucideIcon,
} from "lucide-react";

/** Las 8 secciones obligatorias y las acciones del proyecto que cubre cada una. */
export type ActionStatus = "disponible" | "parcial" | "pendiente";

export interface ActionInfo {
  number: number;
  name: string;
  summary: string;
  /** Estado de implementación: se muestra en el mapa de acciones de cada sección. */
  status?: ActionStatus;
}

export interface SectionInfo {
  title: string;
  icon: LucideIcon;
  description: string;
  actions: ActionInfo[];
}

export const SECTIONS: SectionInfo[] = [
  {
    title: "Panel principal",
    icon: LayoutDashboard,
    description: "Estado de tus equipos, recursos y alertas de un vistazo.",
    actions: [
      { number: 1, name: "Ver tus equipos", summary: "Quién está registrado, quién responde en la red y con quién tienes sesión.", status: "disponible" },
      { number: 2, name: "Resumen de recursos", summary: "Últimos valores de CPU, memoria y disco, con su hora.", status: "disponible" },
    ],
  },
  {
    title: "Equipos y conexiones",
    icon: Server,
    description: "Registra equipos, conéctate y prepara tu espacio de trabajo.",
    actions: [
      { number: 3, name: "Agregar o editar un equipo", summary: "Se guarda en este computador, nunca con contraseñas.", status: "disponible" },
      { number: 4, name: "Conectarse a un equipo", summary: "Sesión segura por SSH (Linux) o WinRM (BOSGAME) con verificación del destino.", status: "disponible" },
      { number: 5, name: "Cerrar la conexión", summary: "Termina la sesión y detiene lo que siga en curso.", status: "disponible" },
      { number: 6, name: "Crear tu perfil", summary: "Tu nombre, equipo de trabajo e identificador.", status: "disponible" },
      { number: 7, name: "Preparar tu espacio de trabajo", summary: "Crea tus carpetas en cada equipo sin borrar nada existente.", status: "disponible" },
      { number: 8, name: "Información del equipo", summary: "Sistema, versión, procesador y memoria instalada.", status: "disponible" },
    ],
  },
  {
    title: "Monitoreo",
    icon: Activity,
    description: "Mide en tiempo real cómo trabaja cada equipo.",
    actions: [
      { number: 9, name: "Uso del procesador", summary: "Porcentaje medido durante un intervalo.", status: "disponible" },
      { number: 10, name: "Uso de memoria", summary: "Total, en uso y disponible.", status: "disponible" },
      { number: 11, name: "Espacio en disco", summary: "Capacidad, usado y libre de cada unidad.", status: "disponible" },
      { number: 12, name: "Programas en ejecución", summary: "Procesos con su PID, CPU y memoria.", status: "disponible" },
    ],
  },
  {
    title: "Red y diagnóstico",
    icon: Network,
    description: "Revisa la red, la conectividad y los puertos de tus equipos.",
    actions: [
      { number: 13, name: "Configuración de red", summary: "IP, MAC, puerta de enlace y DNS de cada interfaz.", status: "disponible" },
      { number: 14, name: "Probar conectividad", summary: "¿Responde el equipo? ¿En cuánto tiempo?", status: "disponible" },
      { number: 15, name: "Comprobar un puerto", summary: "Saber si un servicio acepta conexiones.", status: "disponible" },
    ],
  },
  {
    title: "Administración remota",
    icon: SquareTerminal,
    description: "Consulta servicios y controla los de práctica autorizados.",
    actions: [
      { number: 16, name: "Ver servicios", summary: "Qué servicios hay y en qué estado están.", status: "disponible" },
      { number: 17, name: "Iniciar un servicio", summary: "Lo arranca y confirma que quedó activo.", status: "disponible" },
      { number: 18, name: "Detener un servicio", summary: "Lo detiene y confirma que quedó detenido.", status: "disponible" },
      { number: 19, name: "Reiniciar un servicio", summary: "Lo reinicia y confirma que vuelve a funcionar.", status: "disponible" },
      ...(DIAGNOSTICO_GUIADO
        ? [{ number: 32, name: "Diagnóstico guiado", summary: "Encuentra un puerto inesperado, corrígelo y deja el equipo como estaba.", status: "disponible" as const }]
        : []),
    ],
  },
  {
    title: "Archivos y recuperación",
    icon: FolderSync,
    description: "Explora, transfiere y respalda archivos con integridad verificada.",
    actions: [
      { number: 20, name: "Explorar tus archivos", summary: "Navega por tu espacio de trabajo en el equipo.", status: "disponible" },
      { number: 21, name: "Crear una carpeta", summary: "Organiza tus archivos sin borrar nada.", status: "disponible" },
      { number: 22, name: "Enviar un archivo", summary: "Del computador al equipo, con progreso y verificación.", status: "disponible" },
      { number: 23, name: "Descargar un archivo", summary: "Del equipo a tu computador, con verificación.", status: "disponible" },
      { number: 24, name: "Copiar un archivo", summary: "Duplica un archivo y comprueba que la copia es idéntica.", status: "disponible" },
      { number: 25, name: "Crear un respaldo", summary: "Guarda una copia de seguridad de una carpeta.", status: "disponible" },
      { number: 26, name: "Restaurar un respaldo", summary: "Recupera los archivos y confirma que están completos.", status: "disponible" },
      { number: 31, name: "Recuperar desde otra carpeta", summary: "Trae un archivo de una carpeta fuera de tu espacio.", status: "disponible" },
    ],
  },
  {
    title: "Mantenimiento",
    icon: Wrench,
    description: "Libera espacio limpiando archivos temporales.",
    actions: [
      { number: 27, name: "Analizar temporales", summary: "Muestra qué se puede borrar y cuánto ocupa.", status: "disponible" },
      { number: 28, name: "Limpiar temporales", summary: "Borra solo lo que elijas e informa el espacio liberado.", status: "disponible" },
    ],
  },
  {
    title: "Historial e informes",
    icon: FileClock,
    description: "Todo lo que hiciste, con sus resultados, y tu informe.",
    actions: [
      { number: 29, name: "Historial de actividad", summary: "Cada operación queda registrada, incluso sin conexión.", status: "disponible" },
      { number: 30, name: "Generar un informe", summary: "Resumen de tu trabajo, guardado aquí y en los equipos.", status: "disponible" },
    ],
  },
];
