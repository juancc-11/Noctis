// Tema de cursor elegido por el usuario (preferencia visual de este equipo).
export type CursorTheme = "luna" | "escarabajo" | "sistema";

export const CURSOR_THEMES: { id: CursorTheme; nombre: string; descripcion: string }[] = [
  { id: "luna", nombre: "Luna dorada", descripcion: "Flechas doradas con destellos (predeterminado)." },
  { id: "escarabajo", nombre: "Escarabajo", descripcion: "Silueta del escarabajo del logo; la punta del cuerno señala." },
  { id: "sistema", nombre: "Sistema", descripcion: "Cursores nativos de Windows o Linux." },
];

const KEY = "noctis.cursor";

export function readCursorTheme(): CursorTheme {
  try {
    const v = localStorage.getItem(KEY);
    return v === "escarabajo" || v === "sistema" ? v : "luna";
  } catch {
    return "luna";
  }
}

export function applyCursorTheme(theme: CursorTheme): void {
  document.documentElement.dataset.cursor = theme;
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    /* solo afecta a recordar la preferencia */
  }
}
