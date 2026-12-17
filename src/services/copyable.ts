// Copia con un clic el texto de rutas, huellas SSH e instrucciones (elementos `.copyable`).
// Si el usuario está seleccionando texto, se respeta la selección y no se copia todo.
export function installCopyable(): void {
  document.addEventListener("click", (event) => {
    const el = (event.target as HTMLElement | null)?.closest<HTMLElement>(".copyable");
    if (!el || window.getSelection()?.toString()) return;
    const text = el.textContent?.trim();
    if (!text) return;
    void navigator.clipboard.writeText(text).then(() => {
      el.dataset.copied = "true";
      window.setTimeout(() => delete el.dataset.copied, 1200);
    });
  });
}
