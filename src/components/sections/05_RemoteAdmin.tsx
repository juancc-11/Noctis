import { useState } from "react";
import SectionScaffold from "../common/SectionScaffold";
import ServicesCard from "../services/ServicesCard";
import ServiceControlCard from "../services/ServiceControlCard";
import Diag32Card from "../services/Diag32Card";
import { DIAGNOSTICO_GUIADO } from "../../data/features";
import { api } from "../../services/api";
import { newOpId } from "../../state/format";
import { useNoctis } from "../../state/NoctisContext";
import type { ServicesResponse } from "../../types/network";

export default function RemoteAdmin() {
  const { selectedDevice, connections, refreshPending } = useNoctis();
  const [services, setServices] = useState<Record<string, ServicesResponse>>({});
  const conn = selectedDevice ? connections[selectedDevice.id] : undefined;
  const reason = !selectedDevice ? "Selecciona un equipo." : !conn?.activa ? `Conéctate a ${selectedDevice.nombre} en Equipos y conexiones.` : null;

  // Tras controlar un servicio, se vuelve a consultar la lista para reflejar el estado real.
  async function refresh() {
    void refreshPending();
    if (!selectedDevice || reason) return;
    const res = await api.listServices(selectedDevice.id, newOpId());
    if (res.resultado) setServices((s) => ({ ...s, [selectedDevice.id]: res.resultado! }));
  }

  return (
    <SectionScaffold index={4} requirement={reason ? "Sesión autenticada" : undefined}>
      {DIAGNOSTICO_GUIADO && <Diag32Card />}
      {selectedDevice ? (
        <>
          <ServiceControlCard key={`ctl-${selectedDevice.id}`} device={selectedDevice} disabledReason={reason} onDone={() => void refresh()} />
          <ServicesCard
            key={`svc-${selectedDevice.id}`}
            deviceId={selectedDevice.id}
            disabledReason={reason}
            data={services[selectedDevice.id] ?? null}
            onData={(d) => setServices((s) => ({ ...s, [selectedDevice.id]: d }))}
          />
        </>
      ) : (
        <article className="glass-card span-12">
          <div className="empty-state">
            <strong>No hay equipo seleccionado</strong>
            <span>Registra y conecta un equipo en Equipos y conexiones.</span>
          </div>
        </article>
      )}
    </SectionScaffold>
  );
}
