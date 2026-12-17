import SectionScaffold from "../common/SectionScaffold";
import NetworkConfigCard from "../network/NetworkConfigCard";
import ConnectivityCard from "../network/ConnectivityCard";
import PortCard from "../network/PortCard";
import { useNoctis } from "../../state/NoctisContext";

export default function NetworkDiag() {
  const { selectedDevice, connections } = useNoctis();
  const conn = selectedDevice ? connections[selectedDevice.id] : undefined;
  const reason = !selectedDevice ? "Selecciona un equipo." : !conn?.activa ? `Conéctate a ${selectedDevice.nombre} para consultar su red.` : null;
  return (
    <SectionScaffold index={3}>
      <ConnectivityCard />
      <PortCard />
      {selectedDevice && <NetworkConfigCard key={selectedDevice.id} deviceId={selectedDevice.id} disabledReason={reason} />}
    </SectionScaffold>
  );
}
