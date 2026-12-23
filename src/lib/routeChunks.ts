import { lazy, type ComponentType } from "react";

type PageModule = { default: ComponentType };

interface RouteChunk {
  load: () => Promise<PageModule>;
  Page: ComponentType;
}

/**
 * A lazily split page whose code can be fetched ahead of navigation. Once
 * loaded, the lazy component resolves synchronously, so a route change does
 * not suspend for even a microtask and the previous page never lingers.
 */
function routeChunk(loader: () => Promise<PageModule>): RouteChunk {
  let loaded: PageModule | null = null;
  let pending: Promise<PageModule> | null = null;
  const load = () => {
    pending ??= loader().then(
      (module) => (loaded = module),
      (error: unknown) => {
        pending = null;
        throw error;
      },
    );
    return pending;
  };
  const Page = lazy(() =>
    loaded
      ? ({
          then: (resolve: (module: PageModule) => void) => resolve(loaded!),
        } as Promise<PageModule>)
      : load(),
  );
  return { load, Page };
}

export const scanChunk = routeChunk(() => import("@/features/scan/ScanPage"));
export const statusChunk = routeChunk(
  () => import("@/features/status/StatusPage"),
);
export const cleanupChunk = routeChunk(
  () => import("@/features/cleanup/CleanupPage"),
);
export const appsChunk = routeChunk(() => import("@/features/apps/AppsPage"));
export const runtimesChunk = routeChunk(
  () => import("@/features/runtimes/RuntimesPage"),
);
export const debloatChunk = routeChunk(
  () => import("@/features/debloat/DebloatPage"),
);

export const routeChunks: Record<string, RouteChunk> = {
  "/scan": scanChunk,
  "/status": statusChunk,
  "/cleanup": cleanupChunk,
  "/apps": appsChunk,
  "/runtimes": runtimesChunk,
  "/debloat": debloatChunk,
};

export function preloadRoute(path: string): void {
  void routeChunks[path]?.load().catch(() => undefined);
}

export function preloadScanPage(): void {
  preloadRoute("/scan");
}

/** Fetches every split page, the scan page first, one after another. */
export async function preloadAllRoutes(): Promise<void> {
  for (const chunk of Object.values(routeChunks)) {
    await chunk.load().catch(() => undefined);
  }
}
