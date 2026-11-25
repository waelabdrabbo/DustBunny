import { useCallback, useState } from "react";

/** A set of open keys, e.g. expanded rows, with a stable toggle. */
export function useToggleSet<K>() {
  const [keys, setKeys] = useState<ReadonlySet<K>>(() => new Set());
  const toggle = useCallback((key: K) => {
    setKeys((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }, []);
  return [keys, toggle] as const;
}
