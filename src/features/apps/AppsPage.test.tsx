import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type {
  AppArtifact,
  AppActionMode,
  AppActionPlan,
  CleanupResult,
  InstalledAppRecord,
} from "@/lib/types";
import ConfirmDialog from "@/components/ConfirmDialog";
import AppsPage from "./AppsPage";

const apiMock = vi.hoisted(() => ({
  appsList: vi.fn(),
  appsIcon: vi.fn(),
  appsPlan: vi.fn(),
  appsExecute: vi.fn(),
  appsExecuteBatch: vi.fn(),
  appsQuit: vi.fn(),
  revealPath: vi.fn(),
  quickLook: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      appsList: apiMock.appsList,
      appsIcon: apiMock.appsIcon,
      appsPlan: apiMock.appsPlan,
      appsExecute: apiMock.appsExecute,
      appsExecuteBatch: apiMock.appsExecuteBatch,
      appsQuit: apiMock.appsQuit,
      revealPath: apiMock.revealPath,
      quickLook: apiMock.quickLook,
    },
  };
});

const DAY = 24 * 60 * 60;
const NOW = Math.floor(Date.now() / 1000);

function artifact(
  overrides: Partial<AppArtifact> & Pick<AppArtifact, "path" | "path_b64">,
): AppArtifact {
  return {
    kind: "support",
    allocated: 100_000_000,
    safety: "safe",
    default_selected: true,
    shared_with: [],
    ...overrides,
  };
}

const PHOTO_ID = "com.acme.photo";
const LAB_ID = "com.example.lab";
const CALENDAR_ID = "com.apple.calendar";
const MAILMATE_ID = "com.mailmate.app";
const TINY_ID = "com.example.tiny";
const SAMPLE_ICON =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

function installedApps(): InstalledAppRecord[] {
  return [
    {
      id: PHOTO_ID,
      name: "Photo Pro",
      version: "3.2.1",
      publisher: "Acme",
      install_path: "/Applications/Photo Pro.app",
      source: "app_bundle",
      last_used: NOW - 5 * DAY,
      bundle_bytes: 2_000_000_000,
      data_bytes: 1_000_000_000,
      review_bytes: 0,
      total_bytes: 3_000_000_000,
      running: false,
      protected: false,
      artifacts: [
        artifact({
          kind: "bundle",
          path: "/Applications/Photo Pro.app",
          path_b64: "bundle-photo",
          allocated: 2_000_000_000,
        }),
        artifact({
          kind: "cache",
          path: "/Users/me/Library/Caches/com.acme.photo",
          path_b64: "cache-photo",
          allocated: 400_000_000,
        }),
        artifact({
          kind: "preferences",
          path: "/Users/me/Library/Preferences/com.acme.photo.plist",
          path_b64: "prefs-photo",
          allocated: 100_000,
        }),
        artifact({
          kind: "container",
          path: "/Users/me/Library/Group Containers/acme.shared",
          path_b64: "shared-photo",
          allocated: 500_000_000,
          safety: "risky",
          default_selected: false,
          shared_with: ["Acme Mail", "Acme Notes"],
        }),
      ],
    },
    {
      id: LAB_ID,
      name: "ImageLab",
      version: "1.0",
      publisher: "Example",
      install_path: "/Applications/ImageLab.app",
      source: "app_bundle",
      last_used: NOW - 10 * DAY,
      bundle_bytes: 700_000_000,
      data_bytes: 100_000_000,
      review_bytes: 0,
      total_bytes: 800_000_000,
      running: true,
      protected: false,
      artifacts: [
        artifact({
          kind: "bundle",
          path: "/Applications/ImageLab.app",
          path_b64: "bundle-lab",
          allocated: 700_000_000,
        }),
        artifact({
          kind: "support",
          path: "/Users/me/Library/Application Support/ImageLab",
          path_b64: "support-lab",
          allocated: 100_000_000,
        }),
      ],
    },
    {
      id: CALENDAR_ID,
      name: "Calendar",
      version: null,
      publisher: "Apple",
      install_path: "/System/Applications/Calendar.app",
      source: "app_bundle",
      last_used: NOW - 400 * DAY,
      bundle_bytes: 200_000_000,
      data_bytes: 0,
      review_bytes: 0,
      total_bytes: 200_000_000,
      running: false,
      protected: true,
      artifacts: [
        artifact({
          kind: "bundle",
          path: "/System/Applications/Calendar.app",
          path_b64: "bundle-calendar",
          allocated: 200_000_000,
        }),
      ],
    },
    {
      id: MAILMATE_ID,
      name: "MailMate",
      version: "2.4",
      publisher: "MailMate Software",
      install_path: "/Applications/MailMate.app",
      source: "homebrew_cask",
      last_used: NOW - 200 * DAY,
      bundle_bytes: 50_000_000,
      data_bytes: 550_000_000,
      review_bytes: 2_000_000,
      total_bytes: 600_000_000,
      running: false,
      protected: false,
      artifacts: [
        artifact({
          kind: "bundle",
          path: "/Applications/MailMate.app",
          path_b64: "bundle-mailmate",
          allocated: 50_000_000,
        }),
        artifact({
          kind: "support",
          path: "/Users/me/Library/Application Support/MailMate",
          path_b64: "support-mailmate",
          allocated: 550_000_000,
        }),
        artifact({
          kind: "support",
          path: "/Users/me/Library/Application Support/Locked",
          path_b64: "support-locked",
          allocated: 0,
          default_selected: false,
          unmeasured: true,
        }),
        artifact({
          kind: "logs",
          path: "/Users/me/Library/Logs/MailMate.log",
          path_b64: "logs-mailmate",
          allocated: 2_000_000,
          default_selected: false,
        }),
        artifact({
          kind: "logs",
          path: "/Users/me/Library/Logs/DiagnosticReports/MailMate-*",
          path_b64: "crashes-mailmate",
          allocated: 300_000,
          members: ["crash-a", "crash-b", "crash-c"],
        }),
      ],
    },
    {
      id: TINY_ID,
      name: "Tiny Tool",
      version: "0.1",
      publisher: "Tiny",
      install_path: "/Applications/Tiny Tool.app",
      source: "flatpak",
      last_used: NOW - DAY,
      bundle_bytes: 40_000_000,
      data_bytes: 10_000_000,
      review_bytes: 0,
      total_bytes: 50_000_000,
      running: false,
      protected: false,
      artifacts: [
        artifact({
          kind: "bundle",
          path: "/Applications/Tiny Tool.app",
          path_b64: "bundle-tiny",
          allocated: 40_000_000,
        }),
      ],
    },
  ];
}

function planFor(
  appId: string,
  mode: AppActionMode,
  paths: string[],
): AppActionPlan {
  const app = installedApps().find((entry) => entry.id === appId);
  const items = (app?.artifacts ?? [])
    .filter((entry) => paths.includes(entry.path_b64))
    .map((entry) => ({
      path: entry.path,
      path_b64: entry.path_b64,
      kind: entry.kind,
      safety: entry.safety,
      allocated: entry.allocated,
    }));
  return {
    token: `token-${mode}`,
    app_id: appId,
    mode,
    items,
    total_allocated: items.reduce((sum, item) => sum + item.allocated, 0),
    warnings: [],
  };
}

const executeResult = (): CleanupResult => ({
  token: "done",
  removed: 3,
  failed: 0,
  bytes: 2_400_100_000,
  errors: [],
  finished_at: "2026-11-25T00:00:00Z",
});

function renderApps() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/apps"]}>
        <AppsPage />
        <ConfirmDialog />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return client;
}

function row(appId: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(
    `[data-app-id="${appId}"]`,
  );
  if (!element) throw new Error(`row ${appId} is not rendered`);
  return element;
}

function rowIds(): string[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>("[data-app-id]"),
  ).map((element) => element.dataset.appId ?? "");
}

function rowMain(appId: string): HTMLElement {
  return within(row(appId)).getByRole("button", {
    name: new RegExp(installedApps().find((app) => app.id === appId)!.name),
  });
}

async function openReview(appId: string, action: "Reset App" | "Uninstall") {
  await userEvent.click(
    within(row(appId)).getByRole("button", { name: action }),
  );
  return screen.findByRole("dialog");
}

describe("AppsPage", () => {
  beforeEach(async () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(900);
    await i18n.changeLanguage("en");
    apiMock.appsList.mockReset();
    apiMock.appsIcon.mockReset();
    apiMock.appsPlan.mockReset();
    apiMock.appsExecute.mockReset();
    apiMock.appsExecuteBatch.mockReset();
    apiMock.appsQuit.mockReset();
    apiMock.revealPath.mockReset();
    apiMock.quickLook.mockReset();
    apiMock.appsList.mockResolvedValue(installedApps());
    apiMock.appsIcon.mockImplementation(async (appId: string) =>
      appId === PHOTO_ID ? SAMPLE_ICON : null,
    );
    apiMock.appsPlan.mockImplementation(
      async (appId: string, mode: AppActionMode, paths: string[]) =>
        planFor(appId, mode, paths),
    );
    apiMock.appsExecute.mockResolvedValue(executeResult());
    apiMock.appsExecuteBatch.mockResolvedValue(executeResult());
    apiMock.revealPath.mockResolvedValue(undefined);
    apiMock.quickLook.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("renders a dedicated page header and native app icons with fallbacks", async () => {
    renderApps();
    expect(
      screen.getByRole("heading", { name: "Applications" }),
    ).toBeInTheDocument();
    await screen.findByText("Photo Pro");

    await waitFor(() => {
      const photoIcon = row(PHOTO_ID).querySelector("img.apps-row-icon-img");
      expect(photoIcon).not.toBeNull();
      expect(photoIcon).toHaveAttribute("src", SAMPLE_ICON);
    });
    expect(
      row(TINY_ID).querySelector(".apps-row-icon:not(.has-image)"),
    ).not.toBeNull();
  });

  it("shows a live measuring hint while background sizing is pending", async () => {
    const pending = installedApps().map((entry, index) =>
      index === 0
        ? {
            ...entry,
            bundle_bytes: 0,
            data_bytes: 0,
            review_bytes: 0,
            total_bytes: 0,
            sizes_pending: true,
          }
        : entry,
    );
    apiMock.appsList.mockResolvedValueOnce(pending);
    renderApps();
    await screen.findByText("Photo Pro");

    expect(
      screen.getAllByText("Calculating data sizes…").length,
    ).toBeGreaterThan(0);
  });

  it("filters applications by name, publisher, and bundle id", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    const search = screen.getByRole("textbox", {
      name: "Search applications",
    });

    await user.type(search, "mailmate");
    await waitFor(() => expect(rowIds()).toEqual([MAILMATE_ID]));

    await user.click(screen.getByRole("button", { name: "Clear" }));
    await user.type(search, "Acme");
    await waitFor(() => expect(rowIds()).toEqual([PHOTO_ID]));

    await user.click(screen.getByRole("button", { name: "Clear" }));
    await user.type(search, "com.mailmate.app");
    await waitFor(() => expect(rowIds()).toEqual([MAILMATE_ID]));
  });

  it("sorts by size, data size, recency, and name", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    expect(rowIds()).toEqual([
      PHOTO_ID,
      LAB_ID,
      MAILMATE_ID,
      CALENDAR_ID,
      TINY_ID,
    ]);

    const sort = screen.getByRole("combobox", { name: "Sort by" });

    await user.click(sort);
    await user.click(screen.getByRole("option", { name: "Data size" }));
    await waitFor(() =>
      expect(rowIds()).toEqual([
        PHOTO_ID,
        MAILMATE_ID,
        LAB_ID,
        TINY_ID,
        CALENDAR_ID,
      ]),
    );

    await user.click(sort);
    await user.click(
      screen.getByRole("option", { name: "Least recently used" }),
    );
    await waitFor(() =>
      expect(rowIds()).toEqual([
        CALENDAR_ID,
        MAILMATE_ID,
        LAB_ID,
        PHOTO_ID,
        TINY_ID,
      ]),
    );

    await user.click(sort);
    await user.click(screen.getByRole("option", { name: "Name" }));
    await waitFor(() =>
      expect(rowIds()).toEqual([
        CALENDAR_ID,
        LAB_ID,
        MAILMATE_ID,
        PHOTO_ID,
        TINY_ID,
      ]),
    );
  });

  it("filters large and unused applications", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    await user.click(screen.getByRole("button", { name: "Unused > 90 days" }));
    await waitFor(() => expect(rowIds()).toEqual([MAILMATE_ID, CALENDAR_ID]));

    await user.click(screen.getByRole("button", { name: "Large > 500 MB" }));
    await waitFor(() =>
      expect(rowIds()).toEqual([PHOTO_ID, LAB_ID, MAILMATE_ID]),
    );

    await user.click(screen.getByRole("button", { name: "All" }));
    await waitFor(() => expect(rowIds()).toHaveLength(5));
  });

  it("disables both actions for a running app and names the reason", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("ImageLab");

    const lab = row(LAB_ID);
    const reset = within(lab).getByRole("button", { name: "Reset App" });
    const uninstall = within(lab).getByRole("button", { name: "Uninstall" });

    expect(reset).toBeDisabled();
    expect(uninstall).toBeDisabled();
    const reason = within(lab).getByText(
      "Quit ImageLab before uninstalling or resetting it.",
    );
    expect(reason).toHaveClass("sr-only");
    expect(reason.closest(".apps-row-meta")).not.toBeNull();
    expect(uninstall).toHaveAccessibleDescription(
      "Quit ImageLab before uninstalling or resetting it.",
    );
    fireEvent.pointerMove(within(lab).getByText("Running"), {
      pointerType: "mouse",
    });
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Quit ImageLab before uninstalling or resetting it.",
    );

    await user.click(uninstall);
    expect(apiMock.appsPlan).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("disables both actions for a protected app and names the reason", async () => {
    renderApps();
    await screen.findByText("Calendar");

    const calendar = row(CALENDAR_ID);
    expect(
      within(calendar).getByRole("button", { name: "Reset App" }),
    ).toBeDisabled();
    expect(
      within(calendar).getByRole("button", { name: "Uninstall" }),
    ).toBeDisabled();
    expect(
      within(calendar).getByText(
        "Protected system app. DustBunny will not remove it.",
      ),
    ).toHaveClass("sr-only");
    fireEvent.pointerMove(within(calendar).getByText("Protected"), {
      pointerType: "mouse",
    });
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Protected system app. DustBunny will not remove it.",
    );
  });

  it("renders a skeleton toolbar and rows while the inventory loads", () => {
    apiMock.appsList.mockImplementation(() => new Promise(() => {}));
    renderApps();

    const panel = screen.getByRole("region", { name: "Applications" });
    expect(panel).toHaveAttribute("aria-busy", "true");
    const head = panel.querySelector(".toolbar-skeleton")!;
    expect(head).toHaveAttribute("aria-hidden", "true");
    expect(head.querySelectorAll(".skeleton")).toHaveLength(4);
    expect(
      within(panel).queryByRole("textbox", { name: "Search applications" }),
    ).toBeNull();
    expect(panel.querySelectorAll(".apps-skeleton .skeleton-row")).toHaveLength(
      8,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Loading…");
  });

  it("starts expanded artifacts unchecked and marks shared ones with their neighbours", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    await user.click(rowMain(PHOTO_ID));

    const photo = row(PHOTO_ID);
    const bundle = within(photo).getByRole("checkbox", {
      name: "Select Photo Pro.app",
    });
    expect(bundle).not.toBeChecked();
    expect(bundle).toBeDisabled();

    const cache = within(photo).getByRole("checkbox", {
      name: "Select com.acme.photo",
    });
    expect(cache).not.toBeChecked();

    const shared = within(photo).getByRole("checkbox", {
      name: "Select acme.shared",
    });
    expect(shared).not.toBeChecked();
    expect(
      within(photo).getByText("Shared with Acme Mail · Acme Notes"),
    ).toBeInTheDocument();
    expect(within(photo).getByText("Risky")).toBeInTheDocument();

    await user.click(shared);
    expect(shared).toBeChecked();
    expect(within(photo).queryByText("Possible match")).not.toBeInTheDocument();

    const appCheck = within(photo).getByRole("checkbox", {
      name: "Select Photo Pro for batch uninstall",
    }) as HTMLInputElement;
    expect(appCheck.indeterminate).toBe(true);

    await user.click(appCheck);
    expect(appCheck).toBeChecked();
    expect(bundle).toBeChecked();
    expect(cache).toBeChecked();
    expect(shared).not.toBeChecked();

    await user.click(appCheck);
    expect(appCheck).not.toBeChecked();
    expect(bundle).not.toBeChecked();
    expect(cache).not.toBeChecked();
  });

  it("marks a loosely matched artifact as a possible match", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("MailMate");

    await user.click(rowMain(MAILMATE_ID));

    const mailmate = row(MAILMATE_ID);
    expect(within(mailmate).getByText(/to review$/)).toBeInTheDocument();
    const logs = within(mailmate).getByRole("checkbox", {
      name: "Select MailMate.log",
    });
    expect(logs).not.toBeChecked();
    const logsRow = logs.closest(".apps-artifact-row") as HTMLElement;
    expect(within(logsRow).getByText("Possible match")).toBeInTheDocument();
    const support = within(mailmate).getByRole("checkbox", {
      name: "Select MailMate",
    });
    const supportRow = support.closest(".apps-artifact-row") as HTMLElement;
    expect(
      within(supportRow).queryByText("Possible match"),
    ).not.toBeInTheDocument();
  });

  it("shows a grouped row with its file count and reveals its folder", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("MailMate");

    await user.click(rowMain(MAILMATE_ID));

    const crashes = within(row(MAILMATE_ID)).getByRole("checkbox", {
      name: "Select MailMate-*",
    });
    expect(crashes).not.toBeChecked();
    const crashRow = crashes.closest(".apps-artifact-row") as HTMLElement;
    expect(within(crashRow).getByText("3 files")).toBeInTheDocument();
    const locked = within(row(MAILMATE_ID))
      .getByRole("checkbox", { name: "Select Locked" })
      .closest(".apps-artifact-row") as HTMLElement;
    expect(within(locked).getByText("Not measured")).toBeInTheDocument();
    expect(
      within(crashRow).queryByRole("button", { name: /Quick Look/ }),
    ).not.toBeInTheDocument();

    const [reveal] = within(crashRow).getAllByRole("button", {
      name: /MailMate-\*/,
    });
    await user.click(reveal!);
    expect(apiMock.revealPath).toHaveBeenCalledWith(
      "/Users/me/Library/Logs/DiagnosticReports",
    );
  });

  it("toggles an artifact from anywhere on its row except its actions", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    await user.click(rowMain(PHOTO_ID));

    const shared = within(row(PHOTO_ID)).getByRole("checkbox", {
      name: "Select acme.shared",
    });
    const artifactRow = shared.closest(".apps-artifact-row") as HTMLElement;
    const path = artifactRow.querySelector(
      ".apps-artifact-path",
    ) as HTMLElement;
    expect(path).not.toHaveAttribute("tabindex");
    expect(path).not.toHaveAttribute("data-state");

    await user.click(path);
    expect(shared).toBeChecked();
    const footer = document.querySelector(".apps-footer") as HTMLElement;
    expect(within(footer).getByText("Photo Pro")).toBeInTheDocument();
    expect(within(footer).queryByText(/selected/)).toBeNull();

    const [reveal] = within(artifactRow).getAllByRole("button", {
      name: /acme\.shared/,
    });
    await user.click(reveal!);
    expect(shared).toBeChecked();
    expect(apiMock.revealPath).toHaveBeenCalled();

    await user.click(artifactRow);
    expect(shared).not.toBeChecked();

    const bundle = within(row(PHOTO_ID)).getByRole("checkbox", {
      name: "Select Photo Pro.app",
    });
    await user.click(bundle.closest(".apps-artifact-row") as HTMLElement);
    expect(bundle).not.toBeChecked();
  });

  it("opens with the keyboard and closes on the next activation", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    const main = rowMain(PHOTO_ID);
    main.focus();
    await user.keyboard("{Enter}");
    expect(
      within(row(PHOTO_ID)).getByRole("checkbox", {
        name: "Select Photo Pro.app",
      }),
    ).toBeInTheDocument();

    await user.keyboard(" ");
    expect(main).toHaveAttribute("aria-expanded", "false");
    expect(
      within(row(PHOTO_ID))
        .getByRole("checkbox", { name: "Select Photo Pro.app" })
        .closest("[inert]"),
    ).not.toBeNull();
  });

  it("asks the backend for a reset plan without the app bundle", async () => {
    renderApps();
    await screen.findByText("Photo Pro");

    const dialog = await openReview(PHOTO_ID, "Reset App");

    expect(
      within(dialog).getByRole("heading", { name: "Reset Photo Pro?" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        "Keeps the app but removes its selected caches, preferences, and saved state.",
      ),
    ).toBeInTheDocument();
    await waitFor(() => expect(apiMock.appsPlan).toHaveBeenCalled());

    const call = apiMock.appsPlan.mock.calls.find(
      (entry) => entry[1] === "reset",
    );
    expect(call).toBeTruthy();
    expect(call![0]).toBe(PHOTO_ID);
    expect(call![2]).toEqual(
      expect.arrayContaining(["cache-photo", "prefs-photo"]),
    );
    expect(call![2]).not.toContain("bundle-photo");
  });

  it("asks for an uninstall plan that still carries the app bundle", async () => {
    renderApps();
    await screen.findByText("Photo Pro");

    await openReview(PHOTO_ID, "Uninstall");

    await waitFor(() => expect(apiMock.appsPlan).toHaveBeenCalled());
    const call = apiMock.appsPlan.mock.calls.find(
      (entry) => entry[1] === "uninstall",
    );
    expect(call).toBeTruthy();
    expect(call![2]).toEqual(
      expect.arrayContaining(["bundle-photo", "cache-photo", "prefs-photo"]),
    );
  });

  it("plans only once on open and executes to the Trash after confirmation", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    const dialog = await openReview(PHOTO_ID, "Uninstall");
    expect(
      within(dialog).getByRole("heading", { name: "Uninstall Photo Pro?" }),
    ).toBeInTheDocument();
    expect(apiMock.appsPlan).toHaveBeenCalledTimes(1);
    expect(apiMock.appsExecute).not.toHaveBeenCalled();

    await user.click(
      within(dialog).getByRole("button", { name: /Uninstall .*GB/ }),
    );

    await waitFor(() =>
      expect(apiMock.appsExecute).toHaveBeenCalledWith(
        "token-uninstall",
        "trash",
        true,
      ),
    );
    expect(apiMock.appsPlan).toHaveBeenCalledTimes(1);
    const resultDialog = await screen.findByRole("dialog", {
      name: "Photo Pro uninstalled",
    });
    expect(
      within(resultDialog)
        .getByText(/items moved to Trash/)
        .textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("3 items moved to Trash");
    expect(
      within(resultDialog).getByRole("button", { name: "Show Trash" }),
    ).toBeInTheDocument();
    await user.click(
      within(resultDialog).getByRole("button", { name: "Done" }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    await waitFor(() => expect(apiMock.appsList).toHaveBeenCalledTimes(2));
  });

  it("executes permanently only after the typed confirmation", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    const dialog = await openReview(PHOTO_ID, "Uninstall");
    await user.click(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    );
    await user.click(
      within(dialog).getByRole("button", { name: /^Uninstall and delete/ }),
    );

    const alert = await screen.findByRole("alertdialog");
    expect(apiMock.appsExecute).not.toHaveBeenCalled();

    await user.click(
      within(alert).getByRole("button", { name: "Delete permanently" }),
    );

    await waitFor(() =>
      expect(apiMock.appsExecute).toHaveBeenCalledWith(
        "token-uninstall",
        "permanent",
        true,
      ),
    );
    const resultDialog = await screen.findByRole("dialog", {
      name: "Photo Pro uninstalled",
    });
    expect(
      within(resultDialog)
        .getByText(/items deleted permanently/)
        .textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("3 items deleted permanently");
    expect(
      within(resultDialog).queryByRole("button", { name: "Show Trash" }),
    ).not.toBeInTheDocument();
  });

  it("reviews bulk uninstall with delete mode choice and shows the finish dialog", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    await user.click(
      within(row(PHOTO_ID)).getByRole("checkbox", {
        name: /Select Photo Pro/,
      }),
    );
    const footer = document.querySelector(".apps-footer") as HTMLElement;
    expect(within(footer).getByText("Photo Pro")).toBeInTheDocument();
    expect(
      footer.querySelectorAll(".selection-bar-summary-icons .apps-row-icon"),
    ).toHaveLength(1);

    await user.click(
      within(row(MAILMATE_ID)).getByRole("checkbox", {
        name: /Select MailMate/,
      }),
    );
    expect(within(footer).getByText("Photo Pro, MailMate")).toBeInTheDocument();
    expect(
      footer.querySelectorAll(".selection-bar-summary-icons .apps-row-icon"),
    ).toHaveLength(2);

    await user.click(
      within(row(TINY_ID)).getByRole("checkbox", {
        name: /Select Tiny Tool/,
      }),
    );
    expect(within(footer).getByText("Photo Pro, MailMate")).toBeInTheDocument();
    expect(within(footer).getByText(/\+.*1.*more/)).toBeInTheDocument();
    expect(within(footer).queryByText(/apps selected/)).toBeNull();
    expect(
      footer.querySelectorAll(".selection-bar-summary-icons .apps-row-icon"),
    ).toHaveLength(3);

    await user.click(
      within(row(TINY_ID)).getByRole("checkbox", {
        name: /Select Tiny Tool/,
      }),
    );

    await user.click(
      screen.getByRole("button", { name: "Uninstall selected" }),
    );

    const reviewDialog = await screen.findByRole("dialog");
    expect(
      within(reviewDialog)
        .getByRole("heading")
        .textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("Uninstall 2 applications?");
    expect(within(reviewDialog).getByText("Photo Pro")).toBeInTheDocument();
    expect(within(reviewDialog).getByText("MailMate")).toBeInTheDocument();
    expect(
      within(reviewDialog).getByRole("button", { name: "Delete permanently" }),
    ).toBeInTheDocument();

    await user.click(
      within(reviewDialog).getByRole("button", { name: /Photo Pro/ }),
    );
    expect(
      within(reviewDialog).getByText("/Users/me/Library/Caches/com.acme.photo"),
    ).toBeInTheDocument();

    await user.click(
      within(reviewDialog).getByRole("button", { name: /Uninstall .*GB/ }),
    );

    await waitFor(() =>
      expect(apiMock.appsExecuteBatch).toHaveBeenCalledWith(
        ["token-uninstall", "token-uninstall"],
        "trash",
        true,
      ),
    );
    const resultDialog = await screen.findByRole("dialog");
    expect(
      within(resultDialog).getByRole("button", { name: "Show Trash" }),
    ).toBeInTheDocument();
    expect(
      within(resultDialog).getByRole("button", { name: "Done" }),
    ).toBeInTheDocument();
  });

  it("opens the individual review dialog when one app is checked for batch uninstall", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    await user.click(
      within(row(PHOTO_ID)).getByRole("checkbox", {
        name: /Select Photo Pro/,
      }),
    );
    const footer = document.querySelector(".apps-footer") as HTMLElement;
    expect(within(footer).getByText("Photo Pro")).toBeInTheDocument();
    expect(within(footer).queryByText(/app selected/)).toBeNull();
    expect(
      footer.querySelectorAll(".selection-bar-summary-icons .apps-row-icon"),
    ).toHaveLength(1);

    await user.click(
      screen.getByRole("button", { name: "Uninstall selected" }),
    );

    const reviewDialog = await screen.findByRole("dialog");
    expect(
      within(reviewDialog).getByRole("heading", {
        name: "Uninstall Photo Pro?",
      }),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(
        within(reviewDialog).getByText(
          "/Users/me/Library/Caches/com.acme.photo",
        ),
      ).toBeInTheDocument(),
    );

    await user.click(
      within(reviewDialog).getByRole("button", { name: /Uninstall .*GB/ }),
    );
    await waitFor(() =>
      expect(apiMock.appsExecute).toHaveBeenCalledWith(
        "token-uninstall",
        "trash",
        true,
      ),
    );
    expect(screen.queryByText(/app selected/)).not.toBeInTheDocument();
  });

  it("returns focus to the row action that opened the review", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    const trigger = within(row(PHOTO_ID)).getByRole("button", {
      name: "Uninstall",
    });
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it("shows an empty state when no application is installed", async () => {
    apiMock.appsList.mockResolvedValueOnce([]);
    renderApps();

    expect(
      await screen.findByRole("heading", { name: "No applications found" }),
    ).toBeInTheDocument();
  });

  it("shows a recoverable error state when the application list fails", async () => {
    apiMock.appsList.mockRejectedValueOnce(new Error("apps unavailable"));
    renderApps();

    expect(
      await screen.findByRole("heading", {
        name: "Applications could not be read",
      }),
    ).toBeInTheDocument();
    expect(screen.getByText("apps unavailable")).toBeInTheDocument();

    apiMock.appsList.mockResolvedValue(installedApps());
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(await screen.findByText("Photo Pro")).toBeInTheDocument();
  });

  it("reports a completed refresh in the toolbar band", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    await user.click(screen.getByRole("button", { name: "Refresh" }));

    expect(
      await screen.findByText("Application list refreshed"),
    ).toBeInTheDocument();
  });

  it("keeps the last inventory and reports a failed refresh in the toolbar band", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");
    apiMock.appsList.mockRejectedValueOnce(new Error("refresh failed"));

    await user.click(screen.getByRole("button", { name: "Refresh" }));

    expect(await screen.findByText("refresh failed")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("refresh failed");
    expect(screen.getByText("Photo Pro")).toBeInTheDocument();
  });

  it("reports a quit that left the app running on its row", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("ImageLab");
    const quit = () =>
      within(row(LAB_ID)).getByRole("button", { name: "Quit application" });

    apiMock.appsQuit.mockRejectedValueOnce(new Error("quit blocked"));
    await user.click(quit());
    const failure = await screen.findByText("quit blocked");
    expect(failure.closest(".row-feedback")).not.toBeNull();
    expect(failure.closest(".apps-row")).toBeNull();

    apiMock.appsQuit.mockResolvedValue(
      installedApps().find((app) => app.id === LAB_ID),
    );
    await user.click(quit());
    const stillRunning = await screen.findByText(
      "ImageLab is still running. Close it manually and try again.",
    );
    expect(stillRunning.closest(".row-feedback")).not.toBeNull();
    expect(quit()).toBeInTheDocument();
  });

  it("reports a failed reveal on the artifact row it belongs to", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");
    await user.click(rowMain(PHOTO_ID));

    const shared = within(row(PHOTO_ID)).getByRole("checkbox", {
      name: "Select acme.shared",
    });
    const artifactRow = shared.closest(".apps-artifact-row") as HTMLElement;
    apiMock.revealPath.mockRejectedValueOnce(new Error("reveal denied"));
    const [reveal] = within(artifactRow).getAllByRole("button", {
      name: /acme\.shared/,
    });
    await user.click(reveal!);

    const report = await screen.findByText("reveal denied");
    expect(report.closest(".row-feedback")).not.toBeNull();
    expect(report.closest(".apps-artifact-row")).toBeNull();
  });

  it("clears the previous app plan immediately when opening a second review dialog", async () => {
    const user = userEvent.setup();
    renderApps();
    await screen.findByText("Photo Pro");

    const first = await openReview(PHOTO_ID, "Uninstall");
    expect(
      await within(first).findByText("/Users/me/Library/Caches/com.acme.photo"),
    ).toBeInTheDocument();
    await user.click(within(first).getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );

    apiMock.appsPlan.mockImplementationOnce(() => new Promise(() => {}));
    const second = await openReview(MAILMATE_ID, "Uninstall");
    expect(
      within(second).queryByText("/Users/me/Library/Caches/com.acme.photo"),
    ).not.toBeInTheDocument();
    expect(within(second).getByRole("status")).toHaveTextContent(
      i18n.t("apps.planProgress"),
    );
  });
});
