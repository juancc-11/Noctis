import { invoke } from "@tauri-apps/api/core";
import { listen, type EventCallback, type UnlistenFn } from "@tauri-apps/api/event";

/** true cuando la interfaz corre dentro de la ventana de Tauri (no en un navegador suelto). */
export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function invokeNoctis<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error("Noctis debe abrirse con `npm run tauri dev`; el navegador no tiene acceso al backend en Rust.");
  }
  return invoke<T>(command, args);
}

export function listenNoctis<T>(eventName: string, handler: EventCallback<T>): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return Promise.resolve(() => undefined);
  return listen<T>(eventName, handler);
}
