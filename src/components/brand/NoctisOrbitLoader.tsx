import { useId } from "react";

interface NoctisOrbitLoaderProps {
  /** Tamaño en px (64 px por defecto, como el diseño original). */
  size?: number;
  /** Texto accesible de la operación en curso. */
  label: string;
}

const TRAIL = [0, 1, 2, 3, 4];

/**
 * Mini emblema orbital (de assets-origen/loading_animation_circle.html) para operaciones
 * sin porcentaje conocido: escarabajo orbitando la luna con estela estelar.
 * Animación solo con CSS: desaparece y deja de consumir CPU al desmontarse.
 */
export default function NoctisOrbitLoader({ size = 64, label }: NoctisOrbitLoaderProps) {
  const uid = useId().replace(/:/g, "");
  const id = (name: string) => `${name}-${uid}`;

  return (
    <span className="orbit-loader" role="status" aria-label={label} style={{ width: size, height: size }}>
      <svg viewBox="0 0 300 300" width="100%" height="100%" overflow="visible" aria-hidden="true">
        <defs>
          <radialGradient id={id("aura")} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#5946B2" stopOpacity="0.55" />
            <stop offset="55%" stopColor="#4E30A1" stopOpacity="0.25" />
            <stop offset="100%" stopColor="#1F1B71" stopOpacity="0" />
          </radialGradient>
          <linearGradient id={id("gold")} x1="15%" y1="10%" x2="85%" y2="90%">
            <stop offset="0%" stopColor="#ECD595" stopOpacity="0.98" />
            <stop offset="48%" stopColor="#B8870B" stopOpacity="0.88" />
            <stop offset="100%" stopColor="#A5730C" stopOpacity="0.95" />
          </linearGradient>
          <linearGradient id={id("rim")} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#ECD595" stopOpacity="0.95" />
            <stop offset="50%" stopColor="#ECD595" stopOpacity="0.15" />
            <stop offset="100%" stopColor="#B8870B" stopOpacity="0.7" />
          </linearGradient>
          <linearGradient id={id("wing")} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#ECD595" stopOpacity="0.78" />
            <stop offset="55%" stopColor="#5946B2" stopOpacity="0.38" />
            <stop offset="100%" stopColor="#B8870B" stopOpacity="0.62" />
          </linearGradient>
        </defs>

        <circle cx="150" cy="150" r="126" fill={`url(#${id("aura")})`} />
        <circle cx="150" cy="150" r="96" fill="none" stroke="#5946B2" strokeWidth="1.2" strokeDasharray="4 7" opacity="0.45" />

        <g className="orbit-moon">
          <path d="M 168 86 A 66 66 0 1 0 212 204 A 52 52 0 1 1 168 86 Z" fill={`url(#${id("gold")})`} stroke="#ECD595" strokeWidth="1.8" />
          <path d="M 164 93 A 59 59 0 1 0 204 198 A 53 53 0 1 1 164 93 Z" fill={`url(#${id("rim")})`} opacity="0.7" />
        </g>

        {/* El grupo gira alrededor del centro: el escarabajo queda siempre tangente a la órbita. */}
        <g className="orbit-arm">
          {TRAIL.map((i) => (
            <path
              key={i}
              d="M0 -7 Q1.8 -1.8 7 0 Q1.8 1.8 0 7 Q-1.8 1.8 -7 0 Q-1.8 -1.8 0 -7Z"
              transform={`rotate(${-14 - i * 11} 150 150) translate(150 54) scale(${1 - i * 0.15})`}
              fill={i % 2 ? "#B8870B" : "#ECD595"}
              opacity={0.85 - i * 0.16}
            />
          ))}
          <g transform="translate(150 54) scale(1.55)">
            <g className="orbit-wing-bottom">
              <path d="M -6 -2 C -26 -24, -46 -18, -42 -2 C -38 10, -18 8, -4 2 Z" fill={`url(#${id("wing")})`} stroke="#ECD595" strokeWidth="1.1" />
            </g>
            <g className="orbit-wing-top">
              <path d="M -4 -5 C -22 -34, -48 -32, -46 -14 C -44 0, -20 2, -2 -2 Z" fill={`url(#${id("wing")})`} stroke="#ECD595" strokeWidth="1.3" />
            </g>
            <g stroke="#ECD595" strokeWidth="1.6" strokeLinecap="round" fill="none">
              <path d="M -12 7 L -18 15 L -24 18" />
              <path d="M -2 8 L -6 17 L -11 21" />
              <path d="M 9 7 L 13 15 L 18 17" />
            </g>
            <path d="M -22 3 C -22 -8, -8 -12, 2 -9 L 0 8 C -10 10, -21 8, -22 3 Z" fill={`url(#${id("gold")})`} stroke="#ECD595" strokeWidth="1.4" />
            <path d="M 1 -9 C 8 -11, 14 -8, 15 -1 L 12 7 C 6 8, 2 8, 0 8 Z" fill={`url(#${id("gold")})`} stroke="#ECD595" strokeWidth="1.4" />
            <path d="M 14 -4 C 21 -5, 27 -11, 29 -19 C 31 -12, 29 -2, 22 3 C 19 5, 15 5, 12 5 Z" fill={`url(#${id("gold")})`} stroke="#ECD595" strokeWidth="1.4" />
            <path d="M 10 -9 C 13 -14, 17 -16, 20 -15 C 17 -12, 15 -9, 14 -6 Z" fill="#ECD595" />
            <circle cx="17" cy="0" r="1.8" fill="#1F1B71" stroke="#ECD595" strokeWidth="0.9" />
          </g>
        </g>
      </svg>
    </span>
  );
}
