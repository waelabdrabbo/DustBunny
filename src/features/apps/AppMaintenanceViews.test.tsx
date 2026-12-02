import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { FeedbackProvider } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import { OrphanedLeftoversView } from "./AppMaintenanceViews";

const apiMock = vi.hoisted(() => ({
  appsOrphanedLeftovers: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      appsOrphanedLeftovers: apiMock.appsOrphanedLeftovers,
    },
  };
});

function renderWithQuery(node: React.ReactElement) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <FeedbackProvider>{node}</FeedbackProvider>
    </QueryClientProvider>,
  );
}

describe("AppMaintenanceViews", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    useAppStore.setState({ appsLeftoversNotice: null });
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  it("renders skeleton rows while orphaned leftovers are loading", () => {
    apiMock.appsOrphanedLeftovers.mockImplementation(
      () => new Promise(() => {}),
    );
    const { container } = renderWithQuery(<OrphanedLeftoversView />);
    const panel = screen.getByRole("region", {
      name: i18n.t("apps.viewLeftovers"),
    });
    expect(panel).toHaveAttribute("aria-busy", "true");
    const head = panel.querySelector(".toolbar-skeleton")!;
    expect(head).toHaveAttribute("aria-hidden", "true");
    expect(head.querySelectorAll(".skeleton")).toHaveLength(2);
    expect(within(panel).queryByRole("textbox")).toBeNull();
    expect(within(panel).getByRole("status")).toHaveTextContent(
      i18n.t("apps.measuring"),
    );
    expect(container.querySelectorAll(".skeleton-row")).toHaveLength(6);
    expect(container.querySelector(".inline-loading")).toBeNull();
  });

  it("dismisses the smart-delete notice without leaving the leftovers view", async () => {
    const user = userEvent.setup();
    apiMock.appsOrphanedLeftovers.mockResolvedValue([]);
    useAppStore.setState({
      appsLeftoversNotice: { app: "OldApp", count: 3 },
    });
    renderWithQuery(<OrphanedLeftoversView />);

    await screen.findByText("OldApp moved to Trash");
    await user.click(screen.getByRole("button", { name: "Dismiss" }));

    expect(screen.queryByText("OldApp moved to Trash")).not.toBeInTheDocument();
    expect(useAppStore.getState().appsLeftoversNotice).toBeNull();
  });

  it("collapses leftover groups by default and expands child paths on toggle", async () => {
    const user = userEvent.setup();
    apiMock.appsOrphanedLeftovers.mockResolvedValue([
      {
        id: "com.example.oldapp",
        name: "OldApp",
        total_bytes: 2_048_000,
        items: [
          {
            path: "/Users/me/Library/Application Support/OldApp",
            location: "Application Support",
            allocated: 2_048_000,
          },
        ],
      },
    ]);
    renderWithQuery(<OrphanedLeftoversView />);

    const header = await screen.findByRole("button", { name: /OldApp/ });
    expect(header).toHaveAttribute("aria-expanded", "false");
    expect(
      screen.queryByRole("checkbox", {
        name: "/Users/me/Library/Application Support/OldApp",
      }),
    ).toBeNull();

    await user.click(header);
    expect(header).toHaveAttribute("aria-expanded", "true");
    const childCheck = screen.getByRole("checkbox", {
      name: "/Users/me/Library/Application Support/OldApp",
    }) as HTMLInputElement;
    expect(childCheck.checked).toBe(false);

    await user.click(screen.getByRole("checkbox", { name: "OldApp" }));
    expect(childCheck.checked).toBe(true);
    expect(
      header
        .querySelector(".apps-maint-group-selected")
        ?.textContent?.replace(/[\u2066-\u2069]/g, ""),
    ).toBe("1 selected");
  });
});
