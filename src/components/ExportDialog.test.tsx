import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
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

describe("ExportDialog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApi.pickSaveFile.mockResolvedValue("/tmp/report.json");
    mockApi.scanExport.mockResolvedValue({
      rows: 42,
      bytes_written: 1024,
      format: "json",
      path: "/tmp/report.json",
    });
  });

  it("exports a scan in the chosen format and closes on success", async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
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

    await user.click(screen.getByRole("button", { name: "JSON" }));
    await user.click(screen.getByRole("button", { name: /Save report/i }));

    await waitFor(() => {
      expect(mockApi.scanExport).toHaveBeenCalledWith(
        "scan-1",
        "/tmp/report.json",
        expect.objectContaining({ format: "json", focus_id: 5 }),
      );
    });
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });
});
