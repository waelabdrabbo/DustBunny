import { useEffect, useState } from "react";

/**
 * Returns `value` while open and the last value it held while closed, so a
 * dialog paints the content the reader was looking at through its exit.
 */
export function useHeldValue<T>(open: boolean, value: T): T {
  const [held, setHeld] = useState(value);
  useEffect(() => {
    if (open) setHeld(value);
  }, [open, value]);
  return open ? value : held;
}
