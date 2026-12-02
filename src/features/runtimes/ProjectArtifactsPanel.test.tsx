import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { FeedbackProvider } from "@/lib/feedback";
import ProjectArtifactsPanel from "./ProjectArtifactsPanel";

const apiMock = vi.hoisted(() => ({
  runtimesSweepProjects: vi.fn(),
  runtimesCleanProjectArtifacts: vi.fn(),
  pickFolder: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      runtimesSweepProjects: apiMock.runtimesSweepProjects,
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
    apiMock.runtimesSweepProjects.mockResolvedValue({
      roots: [],
      artifacts: [],
      total_bytes: 0,
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  it("renders a skeleton toolbar and rows while sweeping projects", () => {
    apiMock.runtimesSweepProjects.mockImplementation(
      () => new Promise(() => {}),
    );
    const { container } = renderPanel();
    const panel = screen.getByRole("region", {
      name: i18n.t("runtimes.tabProjects"),
    });
    expect(panel).toHaveAttribute("aria-busy", "true");
    const head = panel.querySelector(".toolbar-skeleton")!;
    expect(head).toHaveAttribute("aria-hidden", "true");
    expect(head.querySelectorAll(".skeleton")).toHaveLength(5);
    expect(within(panel).queryByRole("textbox")).toBeNull();
    expect(container.querySelectorAll(".skeleton-row")).toHaveLength(4);
  });

  it("renders a compact toolbar, non-card empty state, and compact footer", async () => {
    const { container } = renderPanel();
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
});
