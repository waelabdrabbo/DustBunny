import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CopyIcon, MinusIcon, SquareIcon, XIcon } from "@phosphor-icons/react";
import { isTauri } from "@/lib/api";
import { drawsCaptionButtons } from "@/lib/platform";
import { useAppStore } from "@/lib/store";
import { showSnapLayouts } from "@/lib/window";

const SNAP_HOVER_MS = 620;

const GLYPH = {
  minimize: "",
  maximize: "",
  restore: "",
  close: "",
} as const;

/**
 * Windows and Linux have no native title bar here, so the window draws its own
 * caption buttons: Segoe Fluent glyphs on Windows, where holding the pointer on
 * maximize opens Snap Layouts, and round GNOME-style buttons on Linux.
 */
export default function WindowCaptionButtons() {
  const platform = useAppStore((state) => state.platform);
  if (!drawsCaptionButtons(platform) || !isTauri()) return null;
  return <CaptionButtons linux={platform === "linux"} />;
}

function CaptionButtons({ linux }: { linux: boolean }) {
  const { t } = useTranslation();
  const [maximized, setMaximized] = useState(false);
  const [focused, setFocused] = useState(true);
  const snapTimer = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined,
  );

  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    const keep = (unlisten: () => void) => {
      if (disposed) unlisten();
      else unlisteners.push(unlisten);
    };
    const syncMaximized = () =>
      win
        .isMaximized()
        .then((value) => {
          if (disposed) return;
          setMaximized(value);
          document.documentElement.dataset.windowMaximized = String(value);
        })
        .catch(() => {});
    void syncMaximized();
    win
      .onResized(() => void syncMaximized())
      .then(keep)
      .catch(() => {});
    win
      .onFocusChanged(({ payload }) => {
        if (!disposed) setFocused(payload);
      })
      .then(keep)
      .catch(() => {});
    return () => {
      disposed = true;
      clearTimeout(snapTimer.current);
      for (const unlisten of unlisteners) unlisten();
      delete document.documentElement.dataset.windowMaximized;
    };
  }, []);

  const cancelSnap = () => clearTimeout(snapTimer.current);

  if (linux) {
    const iconProps = {
      size: 14,
      weight: "bold" as const,
      "aria-hidden": true,
    };
    return (
      <div className="window-caption is-linux" data-focused={focused}>
        <button
          type="button"
          tabIndex={-1}
          className="window-caption-button"
          aria-label={t("window.minimize")}
          onClick={() => void getCurrentWindow().minimize()}
        >
          <MinusIcon {...iconProps} />
        </button>
        <button
          type="button"
          tabIndex={-1}
          className="window-caption-button"
          aria-label={t(maximized ? "window.restore" : "window.maximize")}
          onClick={() => void getCurrentWindow().toggleMaximize()}
        >
          {maximized ? (
            <CopyIcon {...iconProps} />
          ) : (
            <SquareIcon {...iconProps} />
          )}
        </button>
        <button
          type="button"
          tabIndex={-1}
          className="window-caption-button is-close"
          aria-label={t("window.close")}
          onClick={() => void getCurrentWindow().close()}
        >
          <XIcon {...iconProps} />
        </button>
      </div>
    );
  }

  return (
    <div className="window-caption" data-focused={focused}>
      <button
        type="button"
        tabIndex={-1}
        className="window-caption-button"
        aria-label={t("window.minimize")}
        onClick={() => void getCurrentWindow().minimize()}
      >
        <span aria-hidden="true">{GLYPH.minimize}</span>
      </button>
      <button
        type="button"
        tabIndex={-1}
        className="window-caption-button"
        aria-label={t(maximized ? "window.restore" : "window.maximize")}
        onPointerEnter={() => {
          cancelSnap();
          snapTimer.current = setTimeout(
            () => void showSnapLayouts(),
            SNAP_HOVER_MS,
          );
        }}
        onPointerLeave={cancelSnap}
        onClick={() => {
          cancelSnap();
          void getCurrentWindow().toggleMaximize();
        }}
      >
        <span aria-hidden="true">
          {maximized ? GLYPH.restore : GLYPH.maximize}
        </span>
      </button>
      <button
        type="button"
        tabIndex={-1}
        className="window-caption-button is-close"
        aria-label={t("window.close")}
        onClick={() => void getCurrentWindow().close()}
      >
        <span aria-hidden="true">{GLYPH.close}</span>
      </button>
    </div>
  );
}
