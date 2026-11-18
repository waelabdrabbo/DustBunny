import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";
import { useScanViews } from "@/lib/scan-view";

afterEach(() => {
  useScanViews.setState({ views: {} });
  cleanup();
});

// jsdom has no layout engine. Virtualized lists only need these two APIs to
// mount; rows keep their CSS height, so measured geometry is not required.
if (!("ResizeObserver" in globalThis)) {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver =
    ResizeObserverStub as unknown as typeof ResizeObserver;
}

// Radix Select measures and captures the pointer; jsdom implements neither.
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.scrollIntoView ??= () => {};

// The scan page resets its scroller when the tab changes; jsdom has no scroller.
Element.prototype.scrollTo ??= () => {};

if (!("requestAnimationFrame" in globalThis)) {
  globalThis.requestAnimationFrame = ((callback: FrameRequestCallback) =>
    setTimeout(
      () => callback(performance.now()),
      0,
    )) as unknown as typeof requestAnimationFrame;
  globalThis.cancelAnimationFrame = ((handle: number) =>
    clearTimeout(
      handle as unknown as NodeJS.Timeout,
    )) as typeof cancelAnimationFrame;
}
