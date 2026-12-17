import { useCallback, useState } from "react";
import SectionScaffold from "../common/SectionScaffold";
import FileExplorerCard from "../files/FileExplorerCard";
import BackupCard from "../files/BackupCard";
import RevealedPathCard from "../files/RevealedPathCard";
import { useNoctis } from "../../state/NoctisContext";

export default function FilesRecovery() {
  const { selectedDevice, connections, student, preferences } = useNoctis();
  const [currentPath, setCurrentPath] = useState("");
  const onPathChange = useCallback((p: string) => setCurrentPath(p), []);
  const conn = selectedDevice ? connections[selectedDevice.id] : undefined;
  const reason = !student
    ? "Crea tu perfil en Equipos y conexiones."
    : !selectedDevice
      ? "Selecciona un equipo."
      : !conn?.activa
        ? `Conéctate a ${selectedDevice.nombre} en Equipos y conexiones.`
        : !conn.carpetaLista
          ? `Prepara tu espacio de trabajo en ${selectedDevice.nombre} antes de trabajar con archivos.`
          : null;
  const localHint = !preferences.carpetaLocal ? " Para descargar necesitas elegir la carpeta local." : "";

  return (
    <SectionScaffold index={5} requirement={reason ? "Sesión y espacio de trabajo" : undefined}>
      {selectedDevice ? (
        <>
          <FileExplorerCard key={`ex-${selectedDevice.id}`} device={selectedDevice} disabledReason={reason ? reason + localHint : null} onPathChange={onPathChange} />
          <BackupCard key={`bk-${selectedDevice.id}`} device={selectedDevice} disabledReason={reason} currentPath={currentPath} />
        </>
      ) : (
        <article className="glass-card span-12">
          <div className="empty-state">
            <strong>No hay equipo seleccionado</strong>
            <span>Registra y conecta un equipo en Equipos y conexiones.</span>
          </div>
        </article>
      )}
      <RevealedPathCard />
    </SectionScaffold>
  );
}
