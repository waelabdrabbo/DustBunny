import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Tooltip from "./Tooltip";

describe("Tooltip", () => {
  it("names what the value is once the trigger takes focus", async () => {
    render(
      <Tooltip label="Scan root" value="/Users/me">
        <button type="button">Macintosh HD</button>
      </Tooltip>,
    );

    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();

    fireEvent.focus(screen.getByRole("button", { name: "Macintosh HD" }));

    const tip = await screen.findByRole("tooltip");
    expect(tip).toHaveTextContent("Scan root");
    expect(tip).toHaveTextContent("/Users/me");
  });

  it("leaves the label out when the value speaks for itself", async () => {
    render(
      <Tooltip value="/Users/me">
        <button type="button">Macintosh HD</button>
      </Tooltip>,
    );

    fireEvent.focus(screen.getByRole("button", { name: "Macintosh HD" }));

    const tip = await screen.findByRole("tooltip");
    expect(tip).toHaveTextContent("/Users/me");
    expect(tip.querySelector(".tooltip-label")).toBeNull();
  });

  it("renders a sentence hint in place of a value", async () => {
    render(
      <Tooltip hint="Search names, extensions, and dates">
        <button type="button">Search</button>
      </Tooltip>,
    );

    fireEvent.focus(screen.getByRole("button", { name: "Search" }));

    const tip = await screen.findByRole("tooltip");
    expect(tip).toHaveTextContent("Search names, extensions, and dates");
    expect(tip.querySelector(".tooltip-hint")).not.toBeNull();
    expect(tip.querySelector(".tooltip-value")).toBeNull();
  });
});
