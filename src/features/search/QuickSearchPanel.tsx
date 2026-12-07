import { useEffect, useMemo } from "react";
import { DirectionProvider } from "@radix-ui/react-direction";
import { IconContext, type IconProps } from "@phosphor-icons/react";
import { api, onQuickSearchHidden, onQuickSearchShown } from "@/lib/api";
import { dirForLocale } from "@/lib/format";
import { AppFeedbackProvider, useFeedbackState } from "@/lib/feedback";
import { applyTheme, useAppStore } from "@/lib/store";
import { setWindowTheme } from "@/lib/window";
import { TooltipProvider } from "@/components/Tooltip";
import type { QuickSearchState, Theme } from "@/lib/types";
import SearchOverlay from "./SearchOverlay";
import {
  SearchHostContext,
  type SearchHandoff,
  type SearchHost,
} from "./searchHost";

const ICON_DEFAULTS: IconProps = { size: 24, weight: "bold" };

/** Theme and language are the main window's; adopt them on every summon. */
function adoptPreferences() {
  const store = useAppStore.getState();
  const theme =
    (localStorage.getItem("dustbunny.theme") as Theme | null) ?? "system";
  if (store.theme === theme) applyTheme(theme);
  else store.setTheme(theme);
  void setWindowTheme(theme).catch(() => {});
  const locale = localStorage.getItem("dustbunny.locale") || "en";
  if (store.locale !== locale) store.setLocale(locale);
}

function present(state: QuickSearchState) {
  adoptPreferences();
  document.documentElement.style.setProperty(
    "--quick-search-max",
    `${state.max_height}px`,
  );
  const store = useAppStore.getState();
  store.setSearchSeed("", "index");
  store.setSearchOpen(true);
}

/** Keeps the panel's height on its content, top edge fixed. */
function useFitToDialog(open: boolean) {
  useEffect(() => {
    if (!open) return;
    let observer: ResizeObserver | null = null;
    let frame = 0;
    let last = 0;
    const attach = () => {
      const dialog = document.querySelector<HTMLElement>(".search-dialog");
      if (!dialog) {
        frame = window.requestAnimationFrame(attach);
        return;
      }
      const fit = () => {
        const height = dialog.offsetHeight;
        if (height <= 0 || height === last) return;
        last = height;
        void api.quickSearchFit(height).catch(() => {});
      };
      observer = new ResizeObserver(fit);
      observer.observe(dialog);
      fit();
    };
    attach();
    return () => {
      window.cancelAnimationFrame(frame);
      observer?.disconnect();
    };
  }, [open]);
}

/**
 * The search overlay alone, in the floating panel the global shortcut
 * summons; anything that needs the app is handed to the main window.
 */
export default function QuickSearchPanel() {
  const locale = useAppStore((state) => state.locale);
  const open = useAppStore((state) => state.searchOpen);
  const feedback = useFeedbackState();

  const host = useMemo<SearchHost>(
    () => ({
      panel: true,
      handoff: (handoff: SearchHandoff) => {
        useAppStore.getState().setSearchOpen(false);
        void api.quickSearchHandoff(handoff).catch(() => {});
      },
    }),
    [],
  );

  useEffect(() => {
    const subscriptions = [
      onQuickSearchShown(present),
      onQuickSearchHidden(() => useAppStore.getState().setSearchOpen(false)),
    ];
    void api
      .quickSearchState()
      .then((state) => {
        if (state.visible) present(state);
      })
      .catch(() => {});
    return () => {
      for (const subscription of subscriptions) {
        void subscription.then((stop) => stop());
      }
    };
  }, []);

  useEffect(
    () =>
      useAppStore.subscribe((state, previous) => {
        if (previous.searchOpen && !state.searchOpen) {
          void api.quickSearchHide().catch(() => {});
        }
      }),
    [],
  );

  useFitToDialog(open);

  return (
    <DirectionProvider dir={dirForLocale(locale)}>
      <IconContext.Provider value={ICON_DEFAULTS}>
        <AppFeedbackProvider value={feedback}>
          <TooltipProvider>
            <SearchHostContext.Provider value={host}>
              <SearchOverlay />
            </SearchHostContext.Provider>
          </TooltipProvider>
        </AppFeedbackProvider>
      </IconContext.Provider>
    </DirectionProvider>
  );
}
