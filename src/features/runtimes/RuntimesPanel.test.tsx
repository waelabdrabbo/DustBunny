import {
  QueryClient,
  QueryClientProvider,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect } from "react";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { onRuntimesUpdated } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import type {
  RuntimeExecuteResult,
  RuntimeGroup,
  RuntimeItem,
  RuntimePlan,
} from "@/lib/types";
import RuntimesPanel from "./RuntimesPanel";

const apiMock = vi.hoisted(() => ({
  runtimesProbe: vi.fn(),
  runtimesPlan: vi.fn(),
  runtimesExecute: vi.fn(),
  progress: vi.fn(),
  updates: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    onRuntimesProgress: apiMock.progress,
    onRuntimesUpdated: apiMock.updates,
    api: {
      ...actual.api,
      runtimesProbe: apiMock.runtimesProbe,
      runtimesPlan: apiMock.runtimesPlan,
      runtimesExecute: apiMock.runtimesExecute,
    },
  };
});

function item(
  overrides: Partial<RuntimeItem> & Pick<RuntimeItem, "id">,
): RuntimeItem {
  return {
    runtime: "ollama",
    kind: "model",
    name: overrides.id,
    detail: null,
    bytes: 1_000_000_000,
    measuring: false,
    shared_bytes: 0,
    count: null,
    mtime: null,
    safety: "review",
    default_selected: false,
    command: null,
    path: null,
    requires_daemon: false,
    in_use: false,
    ...overrides,
  };
}

function groups(): RuntimeGroup[] {
  return [
    {
      runtime: "ollama",
      status: "ready",
      location: "/Users/me/.ollama/models",
      total_bytes: 50_000_000_000,
      items: [
        item({
          id: "ollama:qwen2.5-coder:7b",
          name: "qwen2.5-coder:7b",
          bytes: 4_700_000_000,
          command: ["ollama", "rm", "qwen2.5-coder:7b"],
        }),
        item({
          id: "ollama:llama3.3:70b",
          name: "llama3.3:70b",
          detail: "Q4_K_M",
          bytes: 42_500_000_000,
          shared_bytes: 2_000_000_000,
          command: ["ollama", "rm", "llama3.3:70b"],
        }),
      ],
    },
    {
      runtime: "hugging_face",
      status: "ready",
      location: null,
      total_bytes: 9_000_000_000,
      items: [
        item({
          id: "hf:models--meta-llama--Llama-3-8B",
          runtime: "hugging_face",
          name: "meta-llama/Llama-3-8B",
          bytes: 9_000_000_000,
        }),
      ],
    },
    {
      runtime: "docker",
      status: "ready",
      location: "/usr/local/bin/docker",
      total_bytes: 4_000_000_000,
      items: [
        item({
          id: "docker:build_cache",
          runtime: "docker",
          kind: "build_cache",
          name: "build_cache",
          bytes: 800_000_000,
          safety: "safe",
          default_selected: true,
          command: ["docker", "builder", "prune", "-a", "-f"],
          requires_daemon: true,
        }),
        item({
          id: "docker:volumes",
          runtime: "docker",
          kind: "volumes",
          name: "volumes",
          bytes: 3_200_000_000,
          count: 4,
          safety: "risky",
          command: ["docker", "volume", "prune", "-a", "-f"],
          requires_daemon: true,
        }),
      ],
    },
    {
      runtime: "podman",
      status: "daemon_stopped",
      location: null,
      total_bytes: 0,
      items: [],
    },
  ];
}

/** Mirrors the root listener in App.tsx that patches the runtimes cache. */
function UpdatedPanel() {
  const queryClient = useQueryClient();
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | null = null;
    void onRuntimesUpdated((groups) => {
      if (!disposed) queryClient.setQueryData(["runtimes"], groups);
    }).then((unlisten) => {
      if (disposed) unlisten();
      else stop = unlisten;
    });
    return () => {
      disposed = true;
      stop?.();
    };
  }, [queryClient]);
  return <RuntimesPanel />;
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <UpdatedPanel />
    </QueryClientProvider>,
  );
}

describe("RuntimesPanel", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    apiMock.runtimesProbe.mockImplementation(() => Promise.resolve(groups()));
    apiMock.progress.mockResolvedValue(() => {});
    apiMock.updates.mockResolvedValue(() => {});
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  it("lists models largest first with runtime pills and shared-layer notes", async () => {
    renderPanel();
    const section = await screen.findByRole("region", {
      name: "Local AI models",
    });
    const titles = within(section)
      .getAllByRole("listitem")
      .map((row) => row.querySelector("strong")?.textContent);
    expect(titles).toEqual([
      "llama3.3:70b",
      "meta-llama/Llama-3-8B",
      "qwen2.5-coder:7b",
    ]);
    expect(within(section).getAllByText("Ollama").length).toBe(2);
    expect(within(section).getByText("Hugging Face")).toBeTruthy();
    expect(within(section).getByText(/shared with other models/)).toBeTruthy();
  });

  it("flags Docker volumes as risky and leaves them unselected", async () => {
    renderPanel();
    const volumes = await screen.findByRole("checkbox", {
      name: "Select Unused volumes",
    });
    expect((volumes as HTMLInputElement).checked).toBe(false);
    const row = volumes.closest("li")!;
    expect(within(row).getByText("Risky")).toBeTruthy();
    const cache = screen.getByRole("checkbox", { name: "Select Build cache" });
    expect((cache as HTMLInputElement).checked).toBe(true);
    expect(
      screen.getByText(
        "Podman is not running. Start it to see what can be reclaimed.",
      ),
    ).toBeTruthy();
  });

  it("shows the exact command in review and runs the plan by token", async () => {
    const user = userEvent.setup();
    const plan: RuntimePlan = {
      token: "plan-1",
      steps: [
        {
          id: "docker:build_cache",
          runtime: "docker",
          kind: "build_cache",
          name: "build_cache",
          bytes: 800_000_000,
          safety: "safe",
          command: ["docker", "builder", "prune", "-a", "-f"],
          paths: [],
        },
      ],
      total_bytes: 800_000_000,
      warnings: [],
    };
    const result: RuntimeExecuteResult = {
      token: "plan-1",
      steps: [
        {
          id: "docker:build_cache",
          ok: true,
          bytes: 800_000_000,
          trashed: false,
          message: null,
        },
      ],
      bytes: 800_000_000,
      trashed_bytes: 0,
      removed: 1,
      failed: 0,
      finished_at: "2026-11-25T00:00:00Z",
    };
    apiMock.runtimesPlan.mockResolvedValue(plan);
    apiMock.runtimesExecute.mockResolvedValue(result);
    renderPanel();
    const review = await screen.findByRole("button", {
      name: "Review cleanup",
    });
    await user.click(review);
    expect(apiMock.runtimesPlan).toHaveBeenCalledWith(["docker:build_cache"]);
    const dialog = await screen.findByRole("dialog");
    const steps = await within(dialog).findByRole("list", {
      name: "Cleanup steps",
    });
    const command = within(steps).getByText("docker builder prune -a -f");
    expect(command.getAttribute("dir")).toBe("ltr");
    expect(within(steps).getByText("Will run")).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: /Clean up/ }));
    await waitFor(() =>
      expect(apiMock.runtimesExecute).toHaveBeenCalledWith("plan-1"),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(review);
  });

  it("paints rows before sizes arrive and fills them from the measuring pass", async () => {
    let report: ((next: RuntimeGroup[]) => void) | null = null;
    apiMock.updates.mockImplementation((handler) => {
      report = handler;
      return Promise.resolve(() => {});
    });
    const pending = groups();
    const cache = pending[2]!.items[0]!;
    cache.bytes = 0;
    cache.measuring = true;
    apiMock.runtimesProbe.mockResolvedValue(pending);
    renderPanel();
    await screen.findByRole("region", { name: "Local AI models" });
    expect(screen.getByText("Measuring store sizes…")).toBeTruthy();
    const review = screen.getByRole("button", { name: "Review cleanup" });
    expect((review as HTMLButtonElement).disabled).toBe(true);

    act(() => report?.(groups()));

    await waitFor(() =>
      expect(screen.queryByText("Measuring store sizes…")).toBeNull(),
    );
    expect(
      (
        screen.getByRole("button", {
          name: "Review cleanup",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
    const row = screen
      .getByRole("checkbox", { name: "Select Build cache" })
      .closest("li")!;
    expect(within(row).getByText(formatBytes(800_000_000, "en"))).toBeTruthy();
  });

  it("keeps a selection when a refresh replaces the list", async () => {
    const user = userEvent.setup();
    renderPanel();
    const volumes = await screen.findByRole("checkbox", {
      name: "Select Unused volumes",
    });
    await user.click(volumes);
    expect((volumes as HTMLInputElement).checked).toBe(true);
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() =>
      expect(apiMock.runtimesProbe).toHaveBeenCalledWith(true),
    );
    await waitFor(() =>
      expect(
        (
          screen.getByRole("checkbox", {
            name: "Select Unused volumes",
          }) as HTMLInputElement
        ).checked,
      ).toBe(true),
    );
  });

  it("keeps the section title and refresh in the panel header above the list", async () => {
    apiMock.runtimesProbe.mockResolvedValue([
      {
        runtime: "xcode",
        status: "ready",
        location: null,
        total_bytes: 4096,
        items: [
          item({
            id: "xcode:derived_data",
            runtime: "xcode",
            kind: "derived_data",
            name: "DerivedData",
            bytes: 4096,
            safety: "safe",
            default_selected: true,
          }),
        ],
      },
    ]);
    renderPanel();
    const heading = await screen.findByRole("heading", {
      name: "SDKs and package caches",
    });
    const header = heading.closest("header")!;
    expect(
      within(header).getByRole("button", { name: "Refresh" }),
    ).toBeTruthy();
    const list = screen.getByRole("region", {
      name: "SDKs and package caches",
    });
    expect(within(list).queryByRole("button", { name: "Refresh" })).toBeNull();
  });

  it("shows a compact empty state when no runtimes are installed", async () => {
    apiMock.runtimesProbe.mockResolvedValue([]);
    renderPanel();
    expect(
      await screen.findByText("No developer or AI runtimes detected"),
    ).toBeTruthy();
  });
});
