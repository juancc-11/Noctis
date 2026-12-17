import { useCallback, useState } from "react";
import ContextTopBar from "./components/layout/ContextTopBar";
import SidebarNav, { type View } from "./components/layout/SidebarNav";
import SplashScreen from "./components/layout/SplashScreen";
import Home from "./components/sections/00_Home";
import MainPanel from "./components/sections/01_MainPanel";
import DevicesAuth from "./components/sections/02_DevicesAuth";
import Monitoring from "./components/sections/03_Monitoring";
import NetworkDiag from "./components/sections/04_NetworkDiag";
import RemoteAdmin from "./components/sections/05_RemoteAdmin";
import FilesRecovery from "./components/sections/06_FilesRecovery";
import Maintenance from "./components/sections/07_Maintenance";
import HistoryReports from "./components/sections/08_HistoryReports";
import { NoctisProvider } from "./state/NoctisContext";
import { MetricsProvider } from "./state/MetricsContext";
import { QuickDiagProvider } from "./state/QuickDiagContext";
import QuickDiagBanner from "./components/layout/QuickDiagBanner";
import TransferBanner from "./components/layout/TransferBanner";
import { TransferProvider } from "./state/TransferContext";
import type { InitSummary } from "./types/init";

const sections = [
  MainPanel,
  DevicesAuth,
  Monitoring,
  NetworkDiag,
  RemoteAdmin,
  FilesRecovery,
  Maintenance,
  HistoryReports,
] as const;

const COLLAPSED_KEY = "noctis.sidebar.contraido";

// Preferencia visual por equipo; si el almacenamiento no está disponible, el menú inicia contraído.
function readCollapsed(): boolean {
  try {
    return localStorage.getItem(COLLAPSED_KEY) !== "false";
  } catch {
    return true;
  }
}

export default function App() {
  const [summary, setSummary] = useState<InitSummary | null>(null);
  const [view, setView] = useState<View>("inicio");
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const handleReady = useCallback((value: InitSummary) => setSummary(value), []);

  const toggleCollapsed = useCallback(() => {
    setCollapsed((prev) => {
      try {
        localStorage.setItem(COLLAPSED_KEY, String(!prev));
      } catch {
        /* solo afecta a recordar la preferencia */
      }
      return !prev;
    });
  }, []);

  if (!summary) return <SplashScreen onReady={handleReady} />;

  const ActiveSection = view === "inicio" ? null : sections[view];
  return (
    <NoctisProvider summary={summary}>
      <MetricsProvider>
      <QuickDiagProvider>
      <TransferProvider>
      {/* Fuera de .app-shell: su animación de entrada (opacidad/transform) crearía un contexto que impide
          al cristal líquido desenfocar el contenido que pasa por debajo. */}
      <ContextTopBar />
      <div className={collapsed ? "app-shell is-entering sidebar-collapsed" : "app-shell is-entering"}>
        <SidebarNav view={view} onSelect={setView} collapsed={collapsed} onToggleCollapsed={toggleCollapsed} />
        {/* Zona de progreso integrada: diagnóstico rápido (diag://scan-step) y, más adelante, transferencias. */}
        <div className="main-column">
          <div className="progress-slot" aria-live="polite">
            <QuickDiagBanner />
            <TransferBanner />
          </div>
          <main className="main-content" key={String(view)}>
            {ActiveSection ? <ActiveSection /> : <Home onNavigate={setView} />}
          </main>
        </div>
      </div>
      </TransferProvider>
      </QuickDiagProvider>
      </MetricsProvider>
    </NoctisProvider>
  );
}
