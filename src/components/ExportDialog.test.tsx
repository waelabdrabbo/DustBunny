import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import { useAppStore } from "@/lib/store";
import ExportDialog from "./ExportDialog";

const mockApi = vi.hoisted(() => ({
  pickSaveFile: vi.fn(),
  scanExport: vi.fn(),
  cleanupExport: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", () => ({
  api: mockApi,
  isTauri: () => true,
}));

function renderDialog(onOpenChange = vi.fn()) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <ExportDialog
        open
        onOpenChange={onOpenChange}
        scanId="scan-1"
        target="scan"
        focusId={5}
        locale="en"
      />
    </QueryClientProvider>,
  );
  return onOpenChange;
}

describe("ExportDialog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({ platform: "macos" });
    mockApi.pickSaveFile.mockResolvedValue("/tmp/report.json");
    mockApi.scanExport.mockResolvedValue({
      rows: 42,
      bytes_written: 1024,
      format: "json",
      path: "/tmp/report.json",
    });
    mockApi.revealPath.mockResolvedValue(undefined);
  });

  it("exports a scan and stays open in a done state with the saved path", async () => {
    const user = userEvent.setup();
    const onOpenChange = renderDialog();

    await user.click(screen.getByRole("button", { name: "JSON" }));
    await user.click(screen.getByRole("button", { name: /Save report/i }));

    await waitFor(() => {
      expect(mockApi.scanExport).toHaveBeenCalledWith(
        "scan-1",
        "/tmp/report.json",
        expect.objectContaining({ format: "json", focus_id: 5 }),
      );
    });

    expect(await screen.findByText("/tmp/report.json")).toBeInTheDocument();
    expect(screen.getByText(/rows ·/)).toBeInTheDocument();
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(
      screen.queryByRole("button", { name: /Save report/i }),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Show in Finder" }));
    expect(mockApi.revealPath).toHaveBeenCalledWith("/tmp/report.json");

    await user.click(screen.getByRole("button", { name: "Done" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("keeps the dialog open and shows the export failure inline", async () => {
    const user = userEvent.setup();
    const onOpenChange = renderDialog();
    mockApi.scanExport.mockRejectedValueOnce(new Error("disk is full"));

    await user.click(screen.getByRole("button", { name: /Save report/i }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Something went wrong.");
    expect(alert).toHaveTextContent("disk is full");
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(
      screen.getByRole("button", { name: /Save report/i }),
    ).toBeInTheDocument();
  });
});
