import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import AppErrorBoundary from "./AppErrorBoundary";

function Boom(): never {
  throw new Error("boom");
}

describe("AppErrorBoundary", () => {
  it("keeps the window usable when a page throws", () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    render(
      <MemoryRouter>
        <AppErrorBoundary>
          <Boom />
        </AppErrorBoundary>
      </MemoryRouter>,
    );

    expect(
      screen.getByRole("heading", {
        name: "DustBunny encountered an unexpected error",
      }),
    ).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("boom");
    expect(
      screen.getByRole("button", { name: "Try again" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Restart window" }),
    ).toBeInTheDocument();
    spy.mockRestore();
  });
});
