import { useCallback, useEffect, useState, type FocusEvent, type MouseEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createPortal } from "react-dom";
import { House, Info, LogOut, PanelLeftClose, PanelLeftOpen, Settings, type LucideIcon } from "lucide-react";
import NoctisEmblem from "../brand/NoctisEmblem";
import AboutDialog from "./AboutDialog";
import SettingsDialog from "./SettingsDialog";
import ConfirmDialog from "../common/ConfirmDialog";
import { api } from "../../services/api";
import { useNoctis } from "../../state/NoctisContext";
import { isActive, useTransfers } from "../../state/TransferContext";
import { SECTIONS } from "../../data/sections";

/** Vista activa: pantalla de inicio o índice de una de las 8 secciones. */
export type View = "inicio" | number;

interface SidebarNavProps {
  view: View;
  onSelect: (view: View) => void;
  collapsed: boolean;
  onToggleCollapsed: () => void;
}

interface TooltipState {
  top: number;
  left: number;
  title: string;
}

export default function SidebarNav({ view, onSelect, collapsed, onToggleCollapsed }: SidebarNavProps) {
  const [tooltip, setTooltip] = useState<TooltipState | null>(null);
  const [aboutOpen, setAboutOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [exitOpen, setExitOpen] = useState(false);
  const [exitError, setExitError] = useState<string | null>(null);
  const { connections } = useNoctis();
  const { transfers } = useTransfers();
  const sesiones = Object.keys(connections).length;
  const enCurso = Object.values(transfers).filter(isActive).length;
  const exitMessage = [
    sesiones > 0 ? `Se cerrarán ${sesiones} sesión(es) activa(s) y quedará registrado en el historial.` : "No hay sesiones activas.",
    enCurso > 0 ? `Se cancelarán ${enCurso} transferencia(s) en curso; los archivos incompletos no se darán por buenos.` : "",
    "Las contraseñas se borran de la memoria al salir.",
  ]
    .filter(Boolean)
    .join(" ");

  // La X de la ventana pide la misma confirmación que el botón Salir. Antes de que este menú
  // exista (pantalla de carga) no hay escucha y la ventana se cierra normalmente.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void getCurrentWindow()
      .onCloseRequested((event) => {
        event.preventDefault();
        setExitOpen(true);
      })
      .then((u) => (disposed ? u() : (unlisten = u)));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  async function exitApp() {
    setExitOpen(false);
    setExitError(null);
    try {
      await api.exitApp();
    } catch (e) {
      setExitError(`No se pudo cerrar Noctis: ${String(e)}`);
    }
  }

  // Solo con el menú contraído: expandido, el nombre ya está visible junto al icono.
  const showTooltip = useCallback(
    (title: string) => (event: MouseEvent<HTMLElement> | FocusEvent<HTMLElement>) => {
      if (!collapsed) return;
      const rect = event.currentTarget.getBoundingClientRect();
      setTooltip({ top: rect.top + rect.height / 2, left: rect.right + 12, title });
    },
    [collapsed],
  );
  const hideTooltip = useCallback(() => setTooltip(null), []);

  const navButton = (key: string, icon: LucideIcon, label: string, active: boolean, onClick: () => void) => {
    const Icon = icon;
    return (
      <button
        key={key}
        type="button"
        className={active ? "nav-item active" : "nav-item"}
        aria-current={active ? "page" : undefined}
        aria-label={label}
        onClick={onClick}
        onMouseEnter={showTooltip(label)}
        onMouseLeave={hideTooltip}
        onFocus={showTooltip(label)}
        onBlur={hideTooltip}
      >
        <span className="nav-icon">
          <Icon size={20} strokeWidth={1.8} aria-hidden="true" />
        </span>
        <span className="nav-label">{label}</span>
      </button>
    );
  };

  return (
    <aside className={collapsed ? "sidebar is-collapsed" : "sidebar"}>
      <button
        type="button"
        className="sidebar-emblem"
        aria-label="Ir a Inicio"
        onClick={() => onSelect("inicio")}
        onMouseEnter={showTooltip("Inicio")}
        onMouseLeave={hideTooltip}
      >
        <NoctisEmblem size={collapsed ? 44 : 72} />
      </button>

      <nav aria-label="Secciones de Noctis" onScroll={hideTooltip}>
        {navButton("inicio", House, "Inicio", view === "inicio", () => onSelect("inicio"))}
        <div className="nav-divider" role="separator" />
        {SECTIONS.map((section, index) =>
          navButton(section.title, section.icon, section.title, view === index, () => onSelect(index)),
        )}
      </nav>

      <div className="sidebar-footer">
        {navButton("settings", Settings, "Configuración", settingsOpen, () => {
          hideTooltip();
          setSettingsOpen(true);
        })}
        {navButton("about", Info, "Acerca de Noctis", aboutOpen, () => {
          hideTooltip();
          setAboutOpen(true);
        })}
        {navButton("exit", LogOut, "Salir de Noctis", exitOpen, () => {
          hideTooltip();
          setExitOpen(true);
        })}
        {navButton("toggle", collapsed ? PanelLeftOpen : PanelLeftClose, collapsed ? "Expandir menú" : "Contraer menú", false, () => {
          hideTooltip();
          onToggleCollapsed();
        })}
      </div>

      {/* Portal: backdrop-filter del menú crearía un contenedor que recorta elementos fijos. */}
      {tooltip &&
        createPortal(
          <div className="nav-tooltip" role="tooltip" style={{ top: tooltip.top, left: tooltip.left }}>
            {tooltip.title}
          </div>,
          document.body,
        )}
      {settingsOpen && createPortal(<SettingsDialog onClose={() => setSettingsOpen(false)} />, document.body)}
      {aboutOpen && createPortal(<AboutDialog onClose={() => setAboutOpen(false)} />, document.body)}
      {createPortal(
        <ConfirmDialog
          open={exitOpen}
          title="¿Salir de Noctis?"
          message={exitMessage}
          confirmText="Salir"
          danger
          onConfirm={() => void exitApp()}
          onCancel={() => setExitOpen(false)}
        />,
        document.body,
      )}
      {exitError &&
        createPortal(
          <ConfirmDialog open title="No se pudo salir" message={exitError} confirmText="Reintentar" onConfirm={() => void exitApp()} onCancel={() => setExitError(null)} />,
          document.body,
        )}
    </aside>
  );
}
