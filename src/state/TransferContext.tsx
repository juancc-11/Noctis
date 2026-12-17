import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { listenNoctis } from "../services/noctisClient";
import { PROGRESS_EVENT, type TransferProgress } from "../types/files";

interface TransferState {
  /** Transferencias en curso o recién terminadas, por id de operación. */
  transfers: Record<string, TransferProgress>;
  dismiss: (id: string) => void;
}

const TransferContext = createContext<TransferState | null>(null);
const ACTIVE = ["conectando", "transfiriendo", "verificando"];

/** Escucha `transfer://chunk-progress` y conserva el último estado real de cada transferencia. */
export function TransferProvider({ children }: { children: ReactNode }) {
  const [transfers, setTransfers] = useState<Record<string, TransferProgress>>({});

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listenNoctis<TransferProgress>(PROGRESS_EVENT, ({ payload }) => {
      setTransfers((prev) => ({ ...prev, [payload.id]: payload }));
    }).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, []);

  // Las terminadas se retiran solas del banner tras unos segundos (el informe queda en la tarjeta).
  useEffect(() => {
    const done = Object.values(transfers).filter((t) => !ACTIVE.includes(t.estado));
    if (done.length === 0) return;
    const timer = window.setTimeout(() => {
      setTransfers((prev) => Object.fromEntries(Object.entries(prev).filter(([, t]) => ACTIVE.includes(t.estado))));
    }, 6000);
    return () => window.clearTimeout(timer);
  }, [transfers]);

  const value = useMemo<TransferState>(
    () => ({
      transfers,
      dismiss: (id) =>
        setTransfers((prev) => {
          const { [id]: _removed, ...rest } = prev;
          return rest;
        }),
    }),
    [transfers],
  );
  return <TransferContext.Provider value={value}>{children}</TransferContext.Provider>;
}

export function useTransfers(): TransferState {
  const ctx = useContext(TransferContext);
  if (!ctx) throw new Error("useTransfers debe usarse dentro de <TransferProvider>.");
  return ctx;
}

export function isActive(t: TransferProgress): boolean {
  return ACTIVE.includes(t.estado);
}
