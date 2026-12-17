import logo128 from "../../assets/brand/rhino-beetle-logo-128x128.png";
import logo256 from "../../assets/brand/rhino-beetle-logo-256x256.png";

interface NoctisEmblemProps {
  size?: number;
  glow?: boolean;
}

/** Logo oficial: escarabajo rinoceronte dorado sobre la luna creciente. */
export default function NoctisEmblem({ size = 56, glow = false }: NoctisEmblemProps) {
  // Resolución suficiente para pantallas al 200 % sin cargar la versión de 1024 px.
  const src = size > 64 ? logo256 : logo128;
  return (
    <img
      src={src}
      width={size}
      height={size}
      className={glow ? "noctis-emblem emblem-glow" : "noctis-emblem"}
      alt="Emblema de Noctis"
      draggable={false}
    />
  );
}
