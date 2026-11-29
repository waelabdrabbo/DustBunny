import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import {
  OrphanedLeftoversView,
  SystemExtensionsView,
} from "./AppMaintenanceViews";

const apiMock = vi.hoisted(() => ({
  appsOrphanedLeftovers: vi.fn(),
  appsExtensionsList: vi.fn(),
  appsList: vi.fn(),
  appsIcon: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      appsOrphanedLeftovers: apiMock.appsOrphanedLeftovers,
      appsExtensionsList: apiMock.appsExtensionsList,
      appsList: apiMock.appsList,
      appsIcon: apiMock.appsIcon,
    },
  };
});

function renderWithQuery(node: React.ReactElement) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>{node}</QueryClientProvider>,
  );
}

describe("AppMaintenanceViews", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    apiMock.appsList.mockResolvedValue([]);
    apiMock.appsIcon.mockResolvedValue(null);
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
    expect(within(panel).getByRole("status")).toHaveTextContent(
      i18n.t("apps.measuring"),
    );
    expect(container.querySelectorAll(".skeleton-row")).toHaveLength(6);
    expect(container.querySelector(".inline-loading")).toBeNull();
  });

  it("renders skeleton rows while login items and extensions are loading", () => {
    apiMock.appsExtensionsList.mockImplementation(() => new Promise(() => {}));
    const { container } = renderWithQuery(<SystemExtensionsView />);
    const panel = screen.getByRole("region", {
      name: i18n.t("apps.viewExtensions"),
    });
    expect(panel).toHaveAttribute("aria-busy", "true");
    expect(within(panel).getByRole("status")).toHaveTextContent(
      i18n.t("apps.measuring"),
    );
    expect(container.querySelectorAll(".skeleton-row")).toHaveLength(6);
    expect(container.querySelector(".inline-loading")).toBeNull();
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

  it("renders the matching host app icon for login items and extensions", async () => {
    apiMock.appsList.mockResolvedValue([
      {
        id: "com.raycast.macos",
        name: "Raycast",
        version: "1.0",
        publisher: null,
        install_path: "/Applications/Raycast.app",
        source: "app_bundle",
        bundle_bytes: 100,
        data_bytes: 0,
        review_bytes: 0,
        total_bytes: 100,
        last_used: null,
        running: false,
        protected: false,
        artifacts: [],
      },
    ]);
    apiMock.appsIcon.mockResolvedValue("data:image/png;base64,abc");
    apiMock.appsExtensionsList.mockResolvedValue([
      {
        id: "btm:com.raycast.macos.launcher",
        name: "Raycast Launcher",
        kind: "login_item",
        scope: "user",
        enabled: true,
        toggleable: false,
        removable: false,
        path: "/Applications/Raycast.app/Contents/Library/LoginItems/Launcher.app",
        detail: "com.raycast.macos.launcher",
        bundle_id: "com.raycast.macos.launcher",
      },
    ]);

    const { container } = renderWithQuery(<SystemExtensionsView />);
    expect(await screen.findByText("Raycast Launcher")).toBeTruthy();
    await screen.findByRole("list");
    expect(apiMock.appsIcon).toHaveBeenCalledWith("com.raycast.macos", 64);
    const img = container.querySelector(
      ".apps-row-icon-img",
    ) as HTMLImageElement | null;
    expect(img?.getAttribute("src")).toBe("data:image/png;base64,abc");
  });
});
