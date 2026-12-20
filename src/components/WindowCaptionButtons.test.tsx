import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/lib/store";
import WindowCaptionButtons from "./WindowCaptionButtons";

const win = vi.hoisted(() => ({
  minimize: vi.fn(() => Promise.resolve()),
  toggleMaximize: vi.fn(() => Promise.resolve()),
  close: vi.fn(() => Promise.resolve()),
  isMaximized: vi.fn(() => Promise.resolve(false)),
  onResized: vi.fn((_handler: () => void) => Promise.resolve(() => {})),
  onFocusChanged: vi.fn((_handler: (event: { payload: boolean }) => void) =>
    Promise.resolve(() => {}),
  ),
}));

const snap = vi.hoisted(() => vi.fn(() => Promise.resolve()));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => win,
}));

vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  isTauri: () => true,
}));

vi.mock("@/lib/window", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/window")>()),
  showSnapLayouts: snap,
}));

describe("WindowCaptionButtons", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    win.isMaximized.mockResolvedValue(false);
    win.onFocusChanged.mockImplementation(() => Promise.resolve(() => {}));
    useAppStore.setState({ platform: "windows" });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("is absent on macOS, which keeps its native traffic lights", () => {
    useAppStore.setState({ platform: "macos" });
    const { container } = render(<WindowCaptionButtons />);
    expect(container).toBeEmptyDOMElement();
  });

  it("names each control and drives the window", async () => {
    render(<WindowCaptionButtons />);
    await act(async () => {});

    fireEvent.click(screen.getByRole("button", { name: "Minimize" }));
    fireEvent.click(screen.getByRole("button", { name: "Maximize" }));
    fireEvent.click(screen.getByRole("button", { name: "Close" }));

    expect(win.minimize).toHaveBeenCalledOnce();
    expect(win.toggleMaximize).toHaveBeenCalledOnce();
    expect(win.close).toHaveBeenCalledOnce();
  });

  it("offers restore once the window is maximized", async () => {
    win.isMaximized.mockResolvedValue(true);
    render(<WindowCaptionButtons />);
    expect(
      await screen.findByRole("button", { name: "Restore" }),
    ).toBeVisible();
  });

  it("keeps the controls out of the tab order", async () => {
    render(<WindowCaptionButtons />);
    await act(async () => {});
    for (const button of screen.getAllByRole("button")) {
      expect(button).toHaveAttribute("tabindex", "-1");
    }
  });

  it("opens Snap Layouts only after the pointer rests on maximize", async () => {
    vi.useFakeTimers();
    render(<WindowCaptionButtons />);
    await act(async () => {});
    const maximize = screen.getByRole("button", { name: "Maximize" });

    fireEvent.pointerEnter(maximize);
    act(() => vi.advanceTimersByTime(300));
    fireEvent.pointerLeave(maximize);
    act(() => vi.advanceTimersByTime(1000));
    expect(snap).not.toHaveBeenCalled();

    fireEvent.pointerEnter(maximize);
    act(() => vi.advanceTimersByTime(620));
    expect(snap).toHaveBeenCalledOnce();
  });

  it("draws the same controls on Linux, without Snap Layouts", async () => {
    vi.useFakeTimers();
    useAppStore.setState({ platform: "linux" });
    const { container } = render(<WindowCaptionButtons />);
    await act(async () => {});
    expect(container.querySelector(".window-caption.is-linux")).not.toBeNull();

    const maximize = screen.getByRole("button", { name: "Maximize" });
    fireEvent.pointerEnter(maximize);
    act(() => vi.advanceTimersByTime(1000));
    expect(snap).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Minimize" }));
    fireEvent.click(maximize);
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(win.minimize).toHaveBeenCalledOnce();
    expect(win.toggleMaximize).toHaveBeenCalledOnce();
    expect(win.close).toHaveBeenCalledOnce();
  });

  it("marks the document while the window is maximized", async () => {
    win.isMaximized.mockResolvedValue(true);
    const { unmount } = render(<WindowCaptionButtons />);
    await screen.findByRole("button", { name: "Restore" });
    expect(document.documentElement.dataset.windowMaximized).toBe("true");
    unmount();
    expect(document.documentElement.dataset.windowMaximized).toBeUndefined();
  });

  it("dims when the window loses focus", async () => {
    let focusHandler: ((event: { payload: boolean }) => void) | undefined;
    win.onFocusChanged.mockImplementation((handler) => {
      focusHandler = handler;
      return Promise.resolve(() => {});
    });
    const { container } = render(<WindowCaptionButtons />);
    await act(async () => {});
    act(() => focusHandler?.({ payload: false }));
    expect(container.querySelector(".window-caption")).toHaveAttribute(
      "data-focused",
      "false",
    );
  });
});
