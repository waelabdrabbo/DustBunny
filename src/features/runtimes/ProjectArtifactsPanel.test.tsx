import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { FeedbackProvider } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import type { ProjectSweepProgress } from "@/lib/types";
import ProjectArtifactsPanel from "./ProjectArtifactsPanel";

const apiMock = vi.hoisted(() => ({
  listenerFails: false,
  appInfo: vi.fn(),
  runtimesSweepProjects: vi.fn(),
  runtimesCancelProjectSweep: vi.fn(),
  runtimesCleanProjectArtifacts: vi.fn(),
  pickFolder: vi.fn(),
  revealPath: vi.fn(),
  progressHandler: null as ((event: ProjectSweepProgress) => void) | null,
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    onProjectArtifactsProgress: async (
      handler: (event: ProjectSweepProgress) => void,
    ) => {
      if (apiMock.listenerFails) throw new Error("event bridge unavailable");
      apiMock.progressHandler = handler;
      return () => {
        if (apiMock.progressHandler === handler) {
          apiMock.progressHandler = null;
        }
      };
    },
    api: {
      ...actual.api,
      appInfo: apiMock.appInfo,
      runtimesSweepProjects: apiMock.runtimesSweepProjects,
      runtimesCancelProjectSweep: apiMock.runtimesCancelProjectSweep,
      runtimesCleanProjectArtifacts: apiMock.runtimesCleanProjectArtifacts,
      pickFolder: apiMock.pickFolder,
      revealPath: apiMock.revealPath,
    },
  };
});

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <FeedbackProvider>
        <ProjectArtifactsPanel />
      </FeedbackProvider>
    </QueryClientProvider>,
  );
}

describe("ProjectArtifactsPanel", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    useAppStore.getState().setProjectArtifactsRoots(null);
    apiMock.listenerFails = false;
    apiMock.progressHandler = null;
    apiMock.appInfo.mockResolvedValue({
      home_dir: "/Users/me",
    });
    apiMock.runtimesCancelProjectSweep.mockResolvedValue(true);
    apiMock.runtimesSweepProjects.mockResolvedValue({
      roots: [],
      artifacts: [],
      total_bytes: 0,
      truncated: false,
      canceled: false,
      scanned_at: "2026-12-07T00:00:00Z",
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  it("stays idle until the user starts a scan or picks a folder", async () => {
    const user = userEvent.setup();
    const { container } = renderPanel();

    expect(
      screen.getByRole("heading", {
        name: i18n.t("runtimes.projectsStartTitle"),
      }),
    ).toBeInTheDocument();
    expect(
      container.querySelector(".brand-illustration.is-dev-runtimes"),
    ).not.toBeNull();
    expect(
      container.querySelector(".brand-illustration.is-animated"),
    ).toBeNull();
    expect(await screen.findByText("/Users/me")).toHaveAttribute("dir", "ltr");
    expect(container.querySelector(".runtimes-panel-head")).toBeNull();
    expect(container.querySelector(".selection-bar")).toBeNull();
    expect(apiMock.runtimesSweepProjects).not.toHaveBeenCalled();

    apiMock.pickFolder.mockResolvedValueOnce(null);
    await user.click(
      screen.getByRole("button", { name: i18n.t("common.chooseFolder") }),
    );
    expect(apiMock.runtimesSweepProjects).not.toHaveBeenCalled();

    apiMock.pickFolder.mockResolvedValueOnce("/Users/me/code");
    await user.click(
      screen.getByRole("button", { name: i18n.t("common.chooseFolder") }),
    );
    expect(
      await screen.findByText("No project build artifacts found"),
    ).toBeTruthy();
    expect(apiMock.runtimesSweepProjects).toHaveBeenCalledWith([
      "/Users/me/code",
    ]);
  });

  it("animates the bunny, updates the progress bar, and supports stopping", async () => {
    const user = userEvent.setup();
    apiMock.runtimesSweepProjects.mockImplementation(
      () => new Promise(() => {}),
    );
    const { container } = renderPanel();
    await user.click(
      screen.getByRole("button", {
        name: i18n.t("runtimes.projectsStartScan"),
      }),
    );
    expect(apiMock.runtimesSweepProjects).toHaveBeenCalledWith(null);
    const panel = screen.getByRole("region", {
      name: "Scanning Home folder",
    });
    expect(panel).toHaveAttribute("aria-busy", "true");
    expect(
      container.querySelector(
        ".brand-illustration.is-dev-runtimes.is-animated",
      ),
    ).not.toBeNull();
    const bar = screen.getByRole("progressbar", {
      name: i18n.t("scan.progress"),
    });
    expect(bar).toHaveAttribute("aria-valuenow", "0");

    act(() => {
      apiMock.progressHandler?.({
        phase: "sizing",
        current_path: "/Users/me/DustBunny/target",
        dirs_visited: 42,
        artifacts_found: 2,
        artifacts_sized: 1,
        total_bytes: 1_048_576,
        roots_done: 1,
        roots_total: 1,
        elapsed_ms: 1500,
      });
    });

    expect(screen.getByText("/Users/me/DustBunny/target")).toBeInTheDocument();
    expect(bar).toHaveAttribute("aria-valuenow", "70");

    await user.click(screen.getByRole("button", { name: i18n.t("scan.stop") }));
    expect(apiMock.runtimesCancelProjectSweep).toHaveBeenCalledTimes(1);
  });

  it("shows a canceled state with restart and choose folder actions", async () => {
    const user = userEvent.setup();
    apiMock.runtimesSweepProjects.mockResolvedValueOnce({
      roots: ["/Users/me/DustBunny"],
      artifacts: [],
      total_bytes: 0,
      truncated: false,
      canceled: true,
      scanned_at: "2026-12-07T00:00:00Z",
    });
    renderPanel();
    await user.click(
      screen.getByRole("button", {
        name: i18n.t("runtimes.projectsStartScan"),
      }),
    );

    expect(
      await screen.findByText(i18n.t("scan.canceled")),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: i18n.t("cleanup.startAgain") }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: i18n.t("common.chooseFolder") }),
    ).toBeInTheDocument();
  });

  it("renders a compact toolbar, non-card empty state, and compact footer", async () => {
    const user = userEvent.setup();
    const { container } = renderPanel();
    await user.click(
      screen.getByRole("button", {
        name: i18n.t("runtimes.projectsStartScan"),
      }),
    );
    expect(
      await screen.findByText("No project build artifacts found"),
    ).toBeTruthy();
    const toolbar = container.querySelector(".runtimes-panel-head")!;
    expect(toolbar).toHaveClass("toolbar");
    const controls = container.querySelector(".runtimes-panel-controls")!;
    expect(controls.querySelectorAll(".select-trigger.compact")).toHaveLength(
      2,
    );
    expect(container.querySelector(".empty-state.is-card")).toBeNull();
    expect(container.querySelector(".selection-bar.is-compact")).not.toBeNull();
  });

  it("keeps the title above the scroller and renders artifacts as flush rows", async () => {
    const user = userEvent.setup();
    apiMock.runtimesSweepProjects.mockResolvedValue({
      roots: ["/Users/me/work"],
      artifacts: [
        {
          id: "proj-1",
          kind: "node_modules",
          project_name: "demo-app",
          project_path: "/Users/me/work/demo-app",
          artifact_name: "node_modules",
          artifact_path: "/Users/me/work/demo-app/node_modules",
          bytes: 512_000_000,
          project_mtime: 1_700_000_000,
        },
      ],
      total_bytes: 512_000_000,
    });
    const { container } = renderPanel();
    await user.click(
      screen.getByRole("button", {
        name: i18n.t("runtimes.projectsStartScan"),
      }),
    );
    const heading = await screen.findByRole("heading", {
      name: "Project Artifacts",
    });
    const scroller = container.querySelector(".runtimes-scroll") as HTMLElement;
    expect(scroller.contains(heading)).toBe(false);
    expect(container.querySelector(".pro-cleanup-card")).toBeNull();
    const selectAll = screen.getByRole("checkbox", {
      name: "Select all in Project Artifacts",
    }) as HTMLInputElement;
    await user.click(selectAll);
    expect(selectAll.checked).toBe(true);
    const list = screen.getByRole("list", { name: "Project Artifacts" });
    expect(scroller.contains(list)).toBe(true);
    expect(
      (
        within(list).getByRole("checkbox", {
          name: "demo-app node_modules",
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);

    apiMock.runtimesCleanProjectArtifacts.mockResolvedValue({
      token: "proj-done",
      removed: 1,
      failed: 0,
      bytes: 512_000_000,
      errors: [],
      finished_at: "2026-11-30T00:00:00Z",
    });

    await user.click(screen.getByRole("button", { name: "Review cleanup" }));
    const review = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    expect(
      within(review).getByText("demo-app / node_modules"),
    ).toBeInTheDocument();
    await user.click(
      within(review).getByRole("button", { name: /Move .* to Trash/ }),
    );
    expect(apiMock.runtimesCleanProjectArtifacts).toHaveBeenCalledWith(
      ["/Users/me/work/demo-app/node_modules"],
      "trash",
      true,
    );
    const result = await screen.findByRole("dialog", {
      name: "Project artifacts cleaned",
    });
    expect(
      within(result).getByRole("button", { name: "Show Trash" }),
    ).toBeInTheDocument();
    await user.click(within(result).getByRole("button", { name: "Done" }));
  });

  it("shows a failed cleanup error inside the open review dialog", async () => {
    const user = userEvent.setup();
    apiMock.runtimesSweepProjects.mockResolvedValue({
      roots: ["/Users/me/work"],
      artifacts: [
        {
          id: "proj-1",
          kind: "node_modules",
          project_name: "demo-app",
          project_path: "/Users/me/work/demo-app",
          artifact_name: "node_modules",
          artifact_path: "/Users/me/work/demo-app/node_modules",
          bytes: 512_000_000,
          project_mtime: 1_700_000_000,
        },
      ],
      total_bytes: 512_000_000,
    });
    apiMock.runtimesCleanProjectArtifacts.mockRejectedValue(
      new Error("disk busy"),
    );
    renderPanel();
    await user.click(
      screen.getByRole("button", {
        name: i18n.t("runtimes.projectsStartScan"),
      }),
    );

    await user.click(
      await screen.findByRole("checkbox", {
        name: "Select all in Project Artifacts",
      }),
    );
    await user.click(screen.getByRole("button", { name: "Review cleanup" }));
    const review = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    await user.click(
      within(review).getByRole("button", { name: /Move .* to Trash/ }),
    );

    const alert = await within(review).findByRole("alert");
    expect(alert).toHaveTextContent("disk busy");
  });

  it("renders when its progress listener cannot subscribe", async () => {
    apiMock.listenerFails = true;
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    try {
      renderPanel();
      await waitFor(() => expect(warn).toHaveBeenCalled());
      expect(
        screen.getByRole("heading", {
          name: i18n.t("runtimes.projectsStartTitle"),
        }),
      ).toBeInTheDocument();
    } finally {
      warn.mockRestore();
    }
  });
});
