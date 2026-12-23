import { Suspense } from "react";
import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { cleanupChunk, preloadAllRoutes, scanChunk } from "./routeChunks";

vi.mock("@/features/scan/ScanPage", () => ({
  default: () => <p>scan page</p>,
}));
vi.mock("@/features/cleanup/CleanupPage", () => ({
  default: () => <p>cleanup page</p>,
}));
vi.mock("@/features/status/StatusPage", () => ({ default: () => null }));
vi.mock("@/features/apps/AppsPage", () => ({ default: () => null }));
vi.mock("@/features/runtimes/RuntimesPage", () => ({ default: () => null }));
vi.mock("@/features/debloat/DebloatPage", () => ({ default: () => null }));

describe("routeChunks", () => {
  it("renders a preloaded page without suspending", async () => {
    await scanChunk.load();
    const { Page } = scanChunk;
    render(
      <Suspense fallback={<p>loading</p>}>
        <Page />
      </Suspense>,
    );
    expect(screen.getByText("scan page")).toBeInTheDocument();
    expect(screen.queryByText("loading")).toBeNull();
  });

  it("shares one load between callers", async () => {
    expect(cleanupChunk.load()).toBe(cleanupChunk.load());
    await preloadAllRoutes();
    const { Page } = cleanupChunk;
    render(
      <Suspense fallback={<p>loading</p>}>
        <Page />
      </Suspense>,
    );
    expect(screen.getByText("cleanup page")).toBeInTheDocument();
  });
});
