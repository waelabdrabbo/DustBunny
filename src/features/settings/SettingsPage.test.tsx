import { render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import SettingsPage from "./SettingsPage";

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      settingsGet: async () => {
        throw new Error("settings unreadable");
      },
      appInfo: async () => {
        throw new Error("backend unavailable");
      },
      indexStatus: async () => {
        throw new Error("index unavailable");
      },
    },
  };
});

describe("SettingsPage", () => {
  it("replaces an endless loading state with a retryable error", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    );

    expect(
      await screen.findByText("Settings could not be loaded."),
    ).toBeInTheDocument();
    expect(screen.getByText("settings unreadable")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Try again" }),
    ).toBeInTheDocument();
  });
});
