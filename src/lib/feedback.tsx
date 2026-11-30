import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FocusEvent,
  type ReactNode,
} from "react";
import { interactionOrigin } from "./interactionOrigin";
import {
  startDismissTimer,
  successTime,
  type DismissTimer,
} from "./feedbackTimer";

export type FeedbackTone = "success" | "warning" | "error";

export interface FeedbackAction {
  label: string;
  onClick: () => void;
}

export interface FeedbackItem {
  id: number;
  tone: FeedbackTone;
  title?: string;
  message?: string;
  action?: FeedbackAction;
  /** Pauses a self-clearing message while it is pointed at or focused. */
  hold?: DismissTimer["hold"];
  /** The control the reader pressed to cause it, when still on screen. */
  origin?: Element | null;
}

export type FeedbackNotice = Omit<FeedbackItem, "id" | "hold" | "origin">;

/** A run that did some of its work warns; one that did none failed. */
export function outcomeTone(done: number, failed: number): FeedbackTone {
  if (failed === 0) return "success";
  return done > 0 ? "warning" : "error";
}

export interface FeedbackApi {
  /** The surface's own slot: a page-wide or dialog-wide message. */
  feedback: FeedbackItem | null;
  notify: (notice: FeedbackNotice) => void;
  dismiss: () => void;
  /** A named slot inside the surface, drawn by `SectionFeedback`. */
  section: (anchor: string) => FeedbackItem | null;
  notifySection: (anchor: string, notice: FeedbackNotice) => void;
  dismissSection: (anchor: string) => void;
  /** Drops the surface notice and every section slot at once. */
  clear: () => void;
}

const NOOP_API: FeedbackApi = {
  feedback: null,
  notify: () => {},
  dismiss: () => {},
  section: () => null,
  notifySection: () => {},
  dismissSection: () => {},
  clear: () => {},
};

const FeedbackContext = createContext<FeedbackApi | null>(null);
const AppFeedbackContext = createContext<AppFeedbackApi | null>(null);

let feedbackId = 0;

/**
 * One surface's feedback slots: the newest surface notice wins, a success
 * clears itself (pausing while it is read), and warnings and errors wait to
 * be dismissed.
 */
export function useFeedbackState(): FeedbackApi {
  const [feedback, setFeedback] = useState<FeedbackItem | null>(null);
  const [sections, setSections] = useState<Map<string, FeedbackItem>>(
    () => new Map(),
  );
  const surfaceTimer = useRef<DismissTimer | null>(null);
  const sectionTimers = useRef(new Map<string, DismissTimer>());

  const stopSurface = useCallback(() => {
    surfaceTimer.current?.cancel();
    surfaceTimer.current = null;
  }, []);

  const dismiss = useCallback(() => {
    stopSurface();
    setFeedback(null);
  }, [stopSurface]);

  const notify = useCallback(
    (notice: FeedbackNotice) => {
      stopSurface();
      const next: FeedbackItem = {
        ...notice,
        id: ++feedbackId,
        origin: interactionOrigin(),
      };
      if (notice.tone === "success") {
        const timer = startDismissTimer(successTime(notice), () => {
          surfaceTimer.current = null;
          setFeedback((current) => (current?.id === next.id ? null : current));
        });
        surfaceTimer.current = timer;
        next.hold = timer.hold;
      }
      setFeedback(next);
    },
    [stopSurface],
  );

  const stopSection = useCallback((anchor: string) => {
    sectionTimers.current.get(anchor)?.cancel();
    sectionTimers.current.delete(anchor);
  }, []);

  const dismissSection = useCallback(
    (anchor: string) => {
      stopSection(anchor);
      setSections((current) => {
        if (!current.has(anchor)) return current;
        const next = new Map(current);
        next.delete(anchor);
        return next;
      });
    },
    [stopSection],
  );

  const notifySection = useCallback(
    (anchor: string, notice: FeedbackNotice) => {
      stopSection(anchor);
      const next: FeedbackItem = {
        ...notice,
        id: ++feedbackId,
        origin: interactionOrigin(),
      };
      if (notice.tone === "success") {
        const timer = startDismissTimer(successTime(notice), () => {
          sectionTimers.current.delete(anchor);
          setSections((current) => {
            if (current.get(anchor)?.id !== next.id) return current;
            const updated = new Map(current);
            updated.delete(anchor);
            return updated;
          });
        });
        sectionTimers.current.set(anchor, timer);
        next.hold = timer.hold;
      }
      setSections((current) => {
        const updated = new Map(current);
        updated.set(anchor, next);
        return updated;
      });
    },
    [stopSection],
  );

  const clear = useCallback(() => {
    stopSurface();
    for (const timer of sectionTimers.current.values()) timer.cancel();
    sectionTimers.current.clear();
    setFeedback(null);
    setSections((current) => (current.size === 0 ? current : new Map()));
  }, [stopSurface]);

  useEffect(() => {
    const pending = sectionTimers.current;
    return () => {
      stopSurface();
      for (const timer of pending.values()) timer.cancel();
      pending.clear();
    };
  }, [stopSurface]);

  return useMemo(
    () => ({
      feedback,
      notify,
      dismiss,
      section: (anchor: string) => sections.get(anchor) ?? null,
      notifySection,
      dismissSection,
      clear,
    }),
    [feedback, notify, dismiss, sections, notifySection, dismissSection, clear],
  );
}

interface AppFeedbackApi {
  feedback: FeedbackItem | null;
  notify: (notice: FeedbackNotice) => void;
  dismiss: () => void;
}

const APP_NOOP: AppFeedbackApi = {
  feedback: null,
  notify: () => {},
  dismiss: () => {},
};

interface ProviderProps {
  children: ReactNode;
  /** A caller-owned slot, for a component that also publishes to it. */
  value?: FeedbackApi;
}

/** The feedback of a page or a dialog; the nearest slot wins. */
export function FeedbackProvider({ children, value }: ProviderProps) {
  const owned = useFeedbackState();
  const api = value ?? owned;
  return (
    <FeedbackContext.Provider value={api}>{children}</FeedbackContext.Provider>
  );
}

interface AppProviderProps {
  children: ReactNode;
  value: FeedbackApi;
}

/** The app-wide slot, read by the visible page and published to by listeners. */
export function AppFeedbackProvider({ children, value }: AppProviderProps) {
  const api = useMemo<AppFeedbackApi>(
    () => ({
      feedback: value.feedback,
      notify: value.notify,
      dismiss: value.dismiss,
    }),
    [value.feedback, value.notify, value.dismiss],
  );
  return (
    <AppFeedbackContext.Provider value={api}>
      {children}
    </AppFeedbackContext.Provider>
  );
}

export function useFeedback(): FeedbackApi {
  const api = useContext(FeedbackContext);
  const unscoped = !api;
  useEffect(() => {
    if (!unscoped || !import.meta.env.DEV) return;
    console.warn(
      "useFeedback() has no FeedbackProvider above it; its notices are dropped.",
    );
  }, [unscoped]);
  return api ?? NOOP_API;
}

export function useAppFeedback(): AppFeedbackApi {
  return useContext(AppFeedbackContext) ?? APP_NOOP;
}

/**
 * The feedback of the surface a shared hook runs in: the nearest page or
 * dialog, falling back to the app slot for surfaces above the page frame.
 */
export function useSurfaceFeedback(): FeedbackApi {
  const surface = useContext(FeedbackContext);
  const app = useContext(AppFeedbackContext);
  const fromApp = useMemo<FeedbackApi | null>(
    () =>
      app
        ? {
            feedback: app.feedback,
            notify: app.notify,
            dismiss: app.dismiss,
            section: () => null,
            notifySection: (_anchor, notice) => app.notify(notice),
            dismissSection: () => {},
            clear: app.dismiss,
          }
        : null,
    [app],
  );
  return surface ?? fromApp ?? NOOP_API;
}

export interface HoldHandlers {
  onPointerEnter: () => void;
  onPointerLeave: () => void;
  onFocus: () => void;
  onBlur: (event: FocusEvent<HTMLElement>) => void;
}

/** Wires a rendered message to its own countdown, so reading it pauses it. */
export function holdHandlers(item: FeedbackItem | null): HoldHandlers {
  return {
    onPointerEnter: () => item?.hold?.("pointer", true),
    onPointerLeave: () => item?.hold?.("pointer", false),
    onFocus: () => item?.hold?.("focus", true),
    onBlur: (event) => {
      const next = event.relatedTarget as Node | null;
      if (next && event.currentTarget.contains(next)) return;
      item?.hold?.("focus", false);
    },
  };
}
