import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import ScanWizard from "./ScanWizard";

const state = vi.hoisted(() => ({ startScan: vi.fn() }));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      startScan: state.startScan,
    },
  };
});

function renderWizard() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ScanWizard />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("ScanWizard", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    state.startScan.mockReset();
    state.startScan.mockResolvedValue({ id: "scan-1" });
    useAppStore.setState({ wizardOpen: true, wizardRoots: ["/tmp/folder"] });
  });

  afterEach(() => {
    useAppStore.setState({ wizardOpen: false, wizardRoots: [] });
  });

  it("asks only for locations", async () => {
    renderWizard();

    expect(
      await screen.findByRole("dialog", { name: "New scan" }),
    ).toBeInTheDocument();
    expect(screen.getAllByText("/tmp/folder").length).toBeGreaterThan(0);
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0);
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
  });

  it("starts with the saved scan settings", async () => {
    renderWizard();

    await screen.findByRole("dialog", { name: "New scan" });
    await userEvent.click(screen.getByRole("button", { name: "Start scan" }));

    await waitFor(() =>
      expect(state.startScan).toHaveBeenCalledWith({
        roots: ["/tmp/folder"],
        save: true,
      }),
    );
  });
});
