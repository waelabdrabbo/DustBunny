import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { afterEach, describe, expect, it } from "vitest";
import IconButton from "./IconButton";
import Tooltip from "./Tooltip";

describe("Tooltip", () => {
  afterEach(() => {
    delete document.documentElement.dataset.input;
  });

  it("stays closed when a closing menu hands focus back to its button", async () => {
    document.documentElement.dataset.input = "pointer";
    render(
      <DropdownMenu.Root>
        <DropdownMenu.Trigger asChild>
          <IconButton label="More scan actions">⋯</IconButton>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content>
            <DropdownMenu.Item>Rescan</DropdownMenu.Item>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>,
    );
    const trigger = screen.getByRole("button", { name: "More scan actions" });

    fireEvent.pointerDown(trigger, { button: 0 });
    fireEvent.keyDown(await screen.findByRole("menuitem", { name: "Rescan" }), {
      key: "Escape",
    });

    await waitFor(() => expect(trigger).toHaveFocus());
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
  });

  it("still names a button the keyboard tabs to", async () => {
    document.documentElement.dataset.input = "keyboard";
    render(<IconButton label="More scan actions">⋯</IconButton>);

    screen.getByRole("button", { name: "More scan actions" }).focus();

    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "More scan actions",
    );
  });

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

  it("hosts structured content in place of a sentence", async () => {
    render(
      <Tooltip
        content={
          <ul className="tooltip-legend">
            <li className="tooltip-legend-row">Code 28.8 GB</li>
          </ul>
        }
      >
        <button type="button">Usage</button>
      </Tooltip>,
    );

    fireEvent.focus(screen.getByRole("button", { name: "Usage" }));

    const tip = await screen.findByRole("tooltip");
    expect(tip.querySelector(".tooltip-legend-row")).toHaveTextContent(
      "Code 28.8 GB",
    );
    expect(tip.querySelector(".tooltip-hint")).toBeNull();
  });

  it("stays closed when the trigger already shows the whole value", () => {
    render(
      <Tooltip value="/Users/me/notes.txt">
        <button type="button">/Users/me/notes.txt</button>
      </Tooltip>,
    );

    fireEvent.focus(screen.getByRole("button"));

    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
  });

  it("opens when the trigger clips the value it shows", async () => {
    render(
      <Tooltip value="/Users/me/notes.txt">
        <button type="button">/Users/me/notes.txt</button>
      </Tooltip>,
    );
    const trigger = screen.getByRole("button");
    Object.defineProperty(trigger, "scrollWidth", { value: 240 });
    Object.defineProperty(trigger, "clientWidth", { value: 120 });

    fireEvent.focus(trigger);

    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "/Users/me/notes.txt",
    );
  });
});
