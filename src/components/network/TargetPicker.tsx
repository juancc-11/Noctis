import { useNoctis } from "../../state/NoctisContext";

const OTHER = "__otra__";

interface TargetPickerProps {
  /** id de un equipo del inventario, o la dirección escrita. */
  value: string;
  manual: boolean;
  onChange: (value: string, manual: boolean) => void;
}

/** Destino de una prueba: un equipo del inventario o una dirección de la LAN escrita a mano. */
export default function TargetPicker({ value, manual, onChange }: TargetPickerProps) {
  const { devices } = useNoctis();
  return (
    <>
      <label className="field">
        <span>Destino</span>
        <select
          className="input"
          value={manual ? OTHER : value}
          onChange={(e) => (e.target.value === OTHER ? onChange("", true) : onChange(e.target.value, false))}
        >
          {devices.map((d) => (
            <option key={d.id} value={d.id}>
              {d.nombre} · {d.direccion}
            </option>
          ))}
          <option value={OTHER}>Otra dirección de la LAN…</option>
        </select>
      </label>
      {manual && (
        <label className="field">
          <span>Dirección IP</span>
          <input className="input mono" value={value} onChange={(e) => onChange(e.target.value, true)} placeholder="192.168.1.20" spellCheck={false} />
        </label>
      )}
    </>
  );
}
