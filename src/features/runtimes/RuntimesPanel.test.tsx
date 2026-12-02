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
import { FeedbackProvider } from "@/lib/feedback";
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
  revealPath: vi.fn(),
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
      revealPath: apiMock.revealPath,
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

/** i18next isolates interpolated values with bidi marks; tests compare prose. */
function plainText(node: Element | null): string {
  return (node?.textContent ?? "").replace(/[\u2066-\u2069]/g, "");
}

async function expandGroup(
  user: ReturnType<typeof userEvent.setup>,
  name: RegExp,
) {
  const header = await screen.findByRole("button", { name });
  if (header.getAttribute("aria-expanded") === "false") {
    await user.click(header);
  }
  return header;
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <FeedbackProvider>
        <UpdatedPanel />
      </FeedbackProvider>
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

  it("holds the panel's shape with placeholder rows while probing", async () => {
    apiMock.runtimesProbe.mockImplementation(() => new Promise(() => {}));
    const { container } = renderPanel();
    const panel = screen.getByRole("region", {
      name: i18n.t("runtimes.title"),
    });
    expect(panel).toHaveAttribute("aria-busy", "true");
    expect(within(panel).getByRole("status")).toHaveTextContent(
      i18n.t("runtimes.probing"),
    );
    expect(container.querySelectorAll(".skeleton-row")).toHaveLength(4);
    const head = panel.querySelector(".toolbar-skeleton")!;
    expect(head).toHaveAttribute("aria-hidden", "true");
    expect(head.querySelectorAll(".skeleton")).toHaveLength(5);
    expect(container.querySelector(".runtimes-scroll")).not.toBeNull();
    expect(container.querySelector(".runtimes-footer")).not.toBeNull();
  });

  it("groups models under their app, largest first, with shared-layer notes", async () => {
    const user = userEvent.setup();
    renderPanel();
    const ollama = await screen.findByRole("button", { name: /Ollama/ });
    expect(ollama.getAttribute("aria-expanded")).toBe("false");
    const docker = screen.getByRole("button", { name: /Docker/ });
    expect(docker.getAttribute("aria-expanded")).toBe("false");
    await expandGroup(user, /Ollama/);
    await expandGroup(user, /Hugging Face/);
    const section = screen.getByRole("region", { name: "Local AI models" });
    const titles = within(section)
      .getAllByRole("listitem")
      .map((row) => row.querySelector("strong")?.textContent);
    expect(titles).toEqual([
      "llama3.3:70b",
      "qwen2.5-coder:7b",
      "meta-llama/Llama-3-8B",
    ]);
    expect(within(section).getByText(/shared with other models/)).toBeTruthy();
  });

  it("collapses every app store and selects one from its own header", async () => {
    const user = userEvent.setup();
    renderPanel();
    const header = await screen.findByRole("button", { name: /Ollama/ });
    expect(
      screen.queryByRole("checkbox", { name: "Select qwen2.5-coder:7b" }),
    ).toBeNull();
    const groupCheck = screen.getByRole("checkbox", {
      name: "Select all in Ollama",
    }) as HTMLInputElement;
    expect(groupCheck.checked).toBe(false);
    await user.click(groupCheck);
    expect(groupCheck.checked).toBe(true);
    await user.click(header);
    expect(header.getAttribute("aria-expanded")).toBe("true");
    expect(
      (
        screen.getByRole("checkbox", {
          name: "Select qwen2.5-coder:7b",
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);
    const sectionCheck = screen.getByRole("checkbox", {
      name: "Select all in Local AI models",
    }) as HTMLInputElement;
    expect(sectionCheck.indeterminate).toBe(true);
    await user.click(header);
    expect(header.getAttribute("aria-expanded")).toBe("false");
    expect(
      screen
        .getByRole("checkbox", { name: "Select qwen2.5-coder:7b" })
        .closest("[inert]"),
    ).not.toBeNull();
  });

  it("shows the store total and how many items are selected in the header", async () => {
    const user = userEvent.setup();
    renderPanel();
    const header = await expandGroup(user, /Ollama/);
    expect(
      within(header).getByText(formatBytes(50_000_000_000, "en")),
    ).toBeTruthy();
    const subtitle = header.querySelector(".runtimes-group-subtitle");
    expect(plainText(subtitle)).toBe("2 items·/Users/me/.ollama/models");
    expect(within(header).queryByText(/selected/)).toBeNull();
    await user.click(
      screen.getByRole("checkbox", { name: "Select qwen2.5-coder:7b" }),
    );
    expect(plainText(header.querySelector(".runtimes-group-selected"))).toBe(
      "1 selected",
    );
  });

  it("toggles selection from anywhere on the row", async () => {
    const user = userEvent.setup();
    renderPanel();
    await expandGroup(user, /Ollama/);
    const row = (await screen.findByRole("button", {
      name: /qwen2\.5-coder:7b/,
    })) as HTMLButtonElement;
    expect(row.getAttribute("aria-pressed")).toBe("false");
    await user.click(row);
    expect(row.getAttribute("aria-pressed")).toBe("true");
    const checkbox = screen.getByRole("checkbox", {
      name: "Select qwen2.5-coder:7b",
    }) as HTMLInputElement;
    expect(checkbox.checked).toBe(true);
    await user.click(row);
    expect(row.getAttribute("aria-pressed")).toBe("false");
    expect(checkbox.checked).toBe(false);
  });

  it("shows an item's command on its meta line", async () => {
    const user = userEvent.setup();
    renderPanel();
    await expandGroup(user, /Ollama/);
    const command = screen.getByText("ollama rm qwen2.5-coder:7b");
    expect(command.getAttribute("dir")).toBe("ltr");
    expect(command.closest(".runtimes-row-meta")).not.toBeNull();
  });

  it("selects every model in a section with the bulk control", async () => {
    const user = userEvent.setup();
    renderPanel();
    await expandGroup(user, /Ollama/);
    await expandGroup(user, /Hugging Face/);
    const bulk = (await screen.findByRole("checkbox", {
      name: "Select all in Local AI models",
    })) as HTMLInputElement;
    expect(bulk.checked).toBe(false);
    await user.click(bulk);
    expect(bulk.checked).toBe(true);
    for (const name of [
      "Select llama3.3:70b",
      "Select qwen2.5-coder:7b",
      "Select meta-llama/Llama-3-8B",
    ]) {
      expect(
        (screen.getByRole("checkbox", { name }) as HTMLInputElement).checked,
      ).toBe(true);
    }
    await user.click(bulk);
    expect(
      (
        screen.getByRole("checkbox", {
          name: "Select llama3.3:70b",
        }) as HTMLInputElement
      ).checked,
    ).toBe(false);
  });

  it("flags Docker volumes as risky and starts with nothing selected", async () => {
    const user = userEvent.setup();
    renderPanel();
    await expandGroup(user, /Docker/);
    const volumes = await screen.findByRole("checkbox", {
      name: "Select Unused volumes",
    });
    expect((volumes as HTMLInputElement).checked).toBe(false);
    const row = volumes.closest("li")!;
    expect(within(row).getByText("Risky")).toBeTruthy();
    const cache = screen.getByRole("checkbox", { name: "Select Build cache" });
    expect((cache as HTMLInputElement).checked).toBe(false);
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
    await expandGroup(user, /Docker/);
    await user.click(
      await screen.findByRole("checkbox", { name: "Select Build cache" }),
    );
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
    const resultDialog = await screen.findByRole("dialog", {
      name: "Runtime cleanup finished",
    });
    expect(
      within(resultDialog).getByText("1 item deleted permanently"),
    ).toBeTruthy();
    await user.click(
      within(resultDialog).getByRole("button", { name: "Done" }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("paints rows before sizes arrive and fills them from the measuring pass", async () => {
    const user = userEvent.setup();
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
    await expandGroup(user, /Docker/);
    await user.click(
      screen.getByRole("checkbox", { name: "Select Build cache" }),
    );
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
    await expandGroup(user, /Docker/);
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

  it("keeps the toolbar and card title above the list scroller", async () => {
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
    const { container } = renderPanel();
    const heading = await screen.findByRole("heading", {
      name: "SDKs and package caches",
    });
    const head = container.querySelector(".runtimes-panel-head") as HTMLElement;
    const scroller = container.querySelector(".runtimes-scroll") as HTMLElement;
    expect(head).not.toBeNull();
    expect(scroller).not.toBeNull();
    expect(scroller.contains(head)).toBe(false);
    expect(within(head).getByRole("button", { name: "Refresh" })).toBeTruthy();
    expect(scroller.contains(heading)).toBe(false);
    const list = screen.getByRole("region", {
      name: "SDKs and package caches",
    });
    expect(scroller.contains(list)).toBe(true);
    expect(within(list).queryByRole("button", { name: "Refresh" })).toBeNull();
  });

  it("keeps the card title above the scroller across single and multi-section views", async () => {
    const user = userEvent.setup();
    const { container } = renderPanel();
    const allHeading = await screen.findByRole("heading", {
      name: i18n.t("runtimes.title"),
    });
    const scroller = container.querySelector(".runtimes-scroll") as HTMLElement;
    expect(scroller.contains(allHeading)).toBe(false);
    await user.click(screen.getByRole("button", { name: "Local AI models" }));
    const aiHeading = screen.getByRole("heading", {
      name: "Local AI models",
    });
    expect(scroller.contains(aiHeading)).toBe(false);
  });

  it("shows a compact empty state when no runtimes are installed", async () => {
    apiMock.runtimesProbe.mockResolvedValue([]);
    renderPanel();
    expect(
      await screen.findByText("No developer or AI runtimes detected"),
    ).toBeTruthy();
  });

  it("keys multi-root groups independently, distinguishes failed/timed_out status, and lists all step errors", async () => {
    const user = userEvent.setup();
    apiMock.runtimesProbe.mockResolvedValue([
      {
        runtime: "lm_studio",
        status: "ready",
        location: "/Models/A",
        total_bytes: 1_000_000,
        items: [
          item({
            id: "lmstudio:/Models/A:org/m1",
            runtime: "lm_studio",
            name: "org/m1",
            bytes: 1_000_000,
          }),
        ],
      },
      {
        runtime: "lm_studio",
        status: "ready",
        location: "/Models/B",
        total_bytes: 2_000_000,
        items: [
          item({
            id: "lmstudio:/Models/B:org/m2",
            runtime: "lm_studio",
            name: "org/m2",
            bytes: 2_000_000,
          }),
        ],
      },
      {
        runtime: "docker",
        status: "timed_out",
        location: "/usr/local/bin/docker",
        total_bytes: 0,
        items: [],
      },
      {
        runtime: "podman",
        status: "failed",
        location: "/opt/podman/bin/podman",
        total_bytes: 0,
        items: [],
      },
    ]);
    apiMock.runtimesPlan.mockResolvedValue({
      token: "plan-partial",
      steps: [
        {
          id: "lmstudio:/Models/A:org/m1",
          runtime: "lm_studio",
          kind: "model",
          name: "org/m1",
          bytes: 1_000_000,
          safety: "review",
          command: null,
          paths: ["/Models/A/org/m1"],
        },
        {
          id: "lmstudio:/Models/B:org/m2",
          runtime: "lm_studio",
          kind: "model",
          name: "org/m2",
          bytes: 2_000_000,
          safety: "review",
          command: null,
          paths: ["/Models/B/org/m2"],
        },
      ],
      total_bytes: 3_000_000,
      warnings: [],
    });
    apiMock.runtimesExecute.mockResolvedValue({
      token: "plan-partial",
      steps: [
        {
          id: "lmstudio:/Models/A:org/m1",
          ok: false,
          bytes: 0,
          trashed: false,
          message: "first failure",
        },
        {
          id: "lmstudio:/Models/B:org/m2",
          ok: false,
          bytes: 0,
          trashed: false,
          message: "second failure",
        },
      ],
      bytes: 0,
      trashed_bytes: 0,
      removed: 0,
      failed: 2,
      finished_at: "2026-11-25T00:00:00Z",
    });

    renderPanel();
    const lmsHeaders = await screen.findAllByRole("button", {
      name: /LM Studio/,
    });
    expect(lmsHeaders).toHaveLength(2);
    await user.click(lmsHeaders[0]!);
    expect(lmsHeaders[0]!.getAttribute("aria-expanded")).toBe("true");
    expect(lmsHeaders[1]!.getAttribute("aria-expanded")).toBe("false");

    expect(screen.getByText("Timed out")).toBeTruthy();
    expect(screen.getByText("Unavailable")).toBeTruthy();

    await user.click(
      screen.getByRole("checkbox", { name: "Select all in Local AI models" }),
    );
    await user.click(screen.getByRole("button", { name: "Review cleanup" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: /Clean up/ }));
    const resultDialog = await screen.findByRole("dialog", {
      name: "Runtime cleanup finished",
    });
    expect(await within(resultDialog).findByText("first failure")).toBeTruthy();
    expect(within(resultDialog).getByText("second failure")).toBeTruthy();
  });

  it("keeps a failed refresh in the panel", async () => {
    apiMock.runtimesProbe
      .mockResolvedValueOnce(groups())
      .mockRejectedValueOnce(new Error("probe failed"));
    renderPanel();
    await screen.findByRole("button", { name: /Ollama/ });

    await userEvent.click(screen.getByRole("button", { name: "Refresh" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Runtimes could not be read.");
    expect(alert).toHaveTextContent("probe failed");
    expect(alert.closest(".runtimes-panel")).not.toBeNull();
  });

  it("keeps a failed reveal on the runtime row", async () => {
    const user = userEvent.setup();
    const withPaths = groups();
    withPaths[0]!.items[0]!.path = "/Users/me/.ollama/models/qwen";
    apiMock.runtimesProbe.mockResolvedValue(withPaths);
    apiMock.revealPath.mockRejectedValue(new Error("gone"));
    renderPanel();

    await expandGroup(user, /Ollama/);
    const row = (await screen.findByText("qwen2.5-coder:7b")).closest(
      ".runtimes-row",
    ) as HTMLElement;
    const reveal = row.querySelector<HTMLElement>(
      ".runtimes-row-action button",
    );
    if (!reveal) throw new Error("row has no reveal control");
    await user.click(reveal);

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Something went wrong.");
    expect(alert).toHaveTextContent("gone");
    expect(alert.closest(".runtimes-row")).toBe(row);
  });
});
