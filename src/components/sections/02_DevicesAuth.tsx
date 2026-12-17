import SectionScaffold from "../common/SectionScaffold";
import StudentCard from "../devices/StudentCard";
import WorkspaceCard from "../devices/WorkspaceCard";
import InventoryCard from "../devices/InventoryCard";
import ConnectionCard from "../devices/ConnectionCard";
import FoldersCard from "../devices/FoldersCard";
import { DeviceInfoCard } from "../monitoring/MonitorCards";
import { useNoctis } from "../../state/NoctisContext";

export default function DevicesAuth() {
  const { student, selectedDevice, connections } = useNoctis();
  const conn = selectedDevice ? connections[selectedDevice.id] : undefined;
  const infoReason = !selectedDevice ? "Selecciona un equipo." : !conn?.activa ? "Conéctate al equipo primero." : null;
  return (
    <SectionScaffold index={1} requirement={student ? undefined : "Crear tu perfil"}>
      <StudentCard />
      <WorkspaceCard />
      <InventoryCard />
      <ConnectionCard />
      {selectedDevice && <DeviceInfoCard deviceId={selectedDevice.id} muestreoMs={1000} disabledReason={infoReason} className="span-12" />}
      <FoldersCard />
    </SectionScaffold>
  );
}
