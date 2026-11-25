import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import InlineLoading from "./InlineLoading";

describe("InlineLoading", () => {
  it("announces what it waits on", () => {
    render(<InlineLoading label="Checking the plan" />);

    const status = screen.getByRole("status");
    expect(status).toHaveTextContent("Checking the plan");
    expect(status).not.toHaveClass("is-row");
  });

  it("draws as a row under a field", () => {
    render(<InlineLoading label="Searching" layout="row" />);

    expect(screen.getByRole("status")).toHaveClass("is-row");
  });
});
