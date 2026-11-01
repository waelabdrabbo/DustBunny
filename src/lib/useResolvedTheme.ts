import { useEffect, useState } from "react";
import { useAppStore, resolveTheme } from "./store";

export function useResolvedTheme(): "dark" | "light" {
  const theme = useAppStore((state) => state.theme);
  const [system, setSystem] = useState<"dark" | "light">(() =>
    typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-color-scheme: light)")?.matches
      ? "light"
      : "dark",
  );
  useEffect(() => {
    const media = window.matchMedia?.("(prefers-color-scheme: light)");
    if (!media) return;
    const update = () => setSystem(media.matches ? "light" : "dark");
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  return theme === "system" ? system : resolveTheme(theme);
}
