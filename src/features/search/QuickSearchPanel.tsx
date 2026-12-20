import { useEffect, useMemo } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { DirectionProvider } from "@radix-ui/react-direction";
import { IconContext, type IconProps } from "@phosphor-icons/react";
import {
  api,
  onIndexStatus,
  onQuickSearchHidden,
  onQuickSearchShown,
} from "@/lib/api";
import { dirForLocale } from "@/lib/format";
import { AppFeedbackProvider, useFeedbackState } from "@/lib/feedback";
import { applyTheme, useAppStore } from "@/lib/store";
import { setWindowTheme } from "@/lib/window";
import { TooltipProvider } from "@/components/Tooltip";
import type { IndexStatus, QuickSearchState, Theme } from "@/lib/types";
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

/** Keeps the panel's height on its content, top edge fixed, and reveals once painted. */
function useFitToDialog(open: boolean) {
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    let observer: ResizeObserver | null = null;
    let frame = 0;
    let revealFrame1 = 0;
    let revealFrame2 = 0;
    let revealed = false;
    let last = 0;
    const revealAfterPaint = () => {
      if (revealed || cancelled) return;
      revealed = true;
      revealFrame1 = window.requestAnimationFrame(() => {
        revealFrame2 = window.requestAnimationFrame(() => {
          if (!cancelled) void api.quickSearchReveal().catch(() => {});
        });
      });
    };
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
        const animate =
          revealed &&
          window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches !==
            true;
        const fitted = api.quickSearchFit(height, animate).catch(() => {});
        if (!revealed) void fitted.then(revealAfterPaint);
      };
      observer = new ResizeObserver(fit);
      observer.observe(dialog);
      fit();
    };
    attach();
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(frame);
      window.cancelAnimationFrame(revealFrame1);
      window.cancelAnimationFrame(revealFrame2);
      observer?.disconnect();
    };
  }, [open]);
}

/**
 * The search overlay alone, in the floating panel the global shortcut
 * summons; anything that needs the app is handed to the main window.
 */
export default function QuickSearchPanel() {
  const queryClient = useQueryClient();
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
    let disposed = false;
    let pendingShow: QuickSearchState | null = null;
    const statusReady = queryClient
      .prefetchQuery({
        queryKey: ["indexStatus"],
        queryFn: api.indexStatus,
        staleTime: 5_000,
      })
      .catch(() => {});

    const presentWhenReady = (state: QuickSearchState) => {
      if (
        queryClient.getQueryData<IndexStatus>(["indexStatus"]) !== undefined
      ) {
        pendingShow = null;
        present(state);
        return;
      }
      pendingShow = state;
      void statusReady.then(() => {
        if (disposed || !pendingShow) return;
        const next = pendingShow;
        pendingShow = null;
        present(next);
      });
    };

    const subscriptions = [
      onQuickSearchShown(presentWhenReady),
      onQuickSearchHidden(() => {
        pendingShow = null;
        useAppStore.getState().setSearchOpen(false);
      }),
      onIndexStatus((status) => {
        if (disposed) return;
        const previous = queryClient.getQueryData<IndexStatus>(["indexStatus"]);
        queryClient.setQueryData(["indexStatus"], status);
        const transitioned =
          status.state !== previous?.state ||
          status.built_at !== previous?.built_at;
        if (
          transitioned &&
          (status.state === "ready" || status.state === "empty")
        ) {
          void queryClient.invalidateQueries({
            queryKey: ["search", "index"],
          });
        } else if (
          status.state === "ready" &&
          status.updated_at !== previous?.updated_at
        ) {
          void queryClient.invalidateQueries({
            queryKey: ["search", "index"],
            refetchType: "inactive",
          });
        }
      }),
    ];
    void Promise.all([api.quickSearchState(), statusReady])
      .then(([state]) => {
        if (disposed || !state.visible) return;
        pendingShow = null;
        present(state);
      })
      .catch(() => {});
    return () => {
      disposed = true;
      for (const subscription of subscriptions) {
        void subscription.then((stop) => stop());
      }
    };
  }, [queryClient]);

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
