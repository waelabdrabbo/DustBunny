import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { HistoryEntry, VolumeInfo } from "@/lib/types";
import { GB, historyEntry } from "@/test/historyFixtures";
import CleanupPage from "./CleanupPage";

const feed = vi.hoisted(() => ({
  history: [] as HistoryEntry[],
  volumes: [] as VolumeInfo[],
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      historyList: async () => feed.history,
      volumes: async () => feed.volumes,
    },
  };
});

function volume(
  name: string,
  mount: string,
  total: number,
  used: number,
): VolumeInfo {
  return {
    id: mount,
    name,
    mount,
    file_system: "apfs",
    total_bytes: total,
    available_bytes: total - used,
    used_bytes: used,
    removable: false,
    network: false,
    kind: "ssd",
    is_home: mount === "/",
  };
}

function renderCleanup() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CleanupPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("CleanupPage", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
  });

  it("names a whole-volume record by its volume instead of its mount", async () => {
    feed.volumes = [volume("Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      historyEntry({
        id: "disk",
        created_at: "2026-11-02T21:13:00+00:00",
        roots: ["/"],
        available: false,
      }),
    ];
    renderCleanup();

    expect(
      await screen.findByRole("heading", { name: "Macintosh HD" }),
    ).toHaveAttribute("title", "/");
  });
});
