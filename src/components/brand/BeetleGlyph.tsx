import { useId } from "react";

/**
 * Mini escarabajo rinoceronte de la punta de la barra (de assets-origen/loading_animation_bar.html).
 * Las alas solo aletean cuando el contenedor tiene la clase `is-active`.
 */
export default function BeetleGlyph() {
  const uid = useId().replace(/:/g, "");
  const gold = `tip-gold-${uid}`;
  const wing = `tip-wing-${uid}`;
  return (
    <svg viewBox="0 0 56 36" width="100%" height="100%" overflow="visible" aria-hidden="true">
      <defs>
        <linearGradient id={gold} x1="0%" y1="0%" x2="100%" y2="100%">
          <stop offset="0%" stopColor="#ECD595" />
          <stop offset="55%" stopColor="#B8870B" />
          <stop offset="100%" stopColor="#A5730C" />
        </linearGradient>
        <linearGradient id={wing} x1="0%" y1="0%" x2="100%" y2="100%">
          <stop offset="0%" stopColor="#ECD595" stopOpacity="0.85" />
          <stop offset="100%" stopColor="#5946B2" stopOpacity="0.35" />
        </linearGradient>
      </defs>
      <g className="beetle-wing-top">
        <path d="M 18 18 C 8 3, -6 5, -5 15 C -4 21, 9 20, 19 18 Z" fill={`url(#${wing})`} stroke="#ECD595" strokeWidth="1.1" />
      </g>
      <g className="beetle-wing-bottom">
        <path d="M 17 20 C 7 8, -4 11, -3 19 C -2 24, 9 23, 18 20 Z" fill={`url(#${wing})`} stroke="#ECD595" strokeWidth="1" />
      </g>
      <path d="M 14 23 L 10 29 M 22 24 L 20 30 M 30 23 L 33 29" stroke="#ECD595" strokeWidth="1.6" strokeLinecap="round" />
      <ellipse cx="18" cy="20" rx="11" ry="6.2" fill={`url(#${gold})`} stroke="#ECD595" strokeWidth="1.1" />
      <ellipse cx="29" cy="19.5" rx="6.2" ry="5.5" fill={`url(#${gold})`} stroke="#ECD595" strokeWidth="1.1" />
      <path d="M 34 18 C 41 17, 46 12, 48 6 C 49 12, 46 20, 39 22 L 34 22 Z" fill={`url(#${gold})`} stroke="#ECD595" strokeWidth="1.1" />
      <circle cx="37" cy="19.5" r="1.4" fill="#1F1B71" stroke="#ECD595" strokeWidth="0.7" />
    </svg>
  );
}

/** Chispa estelar de cuatro puntas usada en la estela. */
export function SparkStar() {
  return (
    <svg viewBox="0 0 24 24" width="100%" height="100%" fill="currentColor" aria-hidden="true">
      <path d="M12 1 L14.5 9.5 L23 12 L14.5 14.5 L12 23 L9.5 14.5 L1 12 L9.5 9.5 Z" />
    </svg>
  );
}
