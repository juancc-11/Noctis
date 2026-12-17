import { useCallback, useRef, useState } from "react";

export function useAsyncOperation<TArgs, TResult>() {
  const controllerRef = useRef<AbortController | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<TResult | null>(null);

  const run = useCallback(async (operation: (args: TArgs, signal: AbortSignal) => Promise<TResult>, args: TArgs) => {
    controllerRef.current?.abort();
    const controller = new AbortController();
    controllerRef.current = controller;
    setLoading(true);
    setError(null);
    try {
      const value = await operation(args, controller.signal);
      if (!controller.signal.aborted) setResult(value);
      return value;
    } catch (caught) {
      if (!controller.signal.aborted) {
        setError(caught instanceof Error ? caught.message : "La operacion fallo.");
      }
      return null;
    } finally {
      if (controllerRef.current === controller) setLoading(false);
    }
  }, []);

  const cancel = useCallback(() => controllerRef.current?.abort(), []);
  return { loading, error, result, run, cancel };
}
