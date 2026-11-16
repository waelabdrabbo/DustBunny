import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import HelpPage from "./HelpPage";

const scrollIntoView = vi.fn();

beforeEach(async () => {
  await i18n.changeLanguage("en");
  scrollIntoView.mockReset();
  Element.prototype.scrollIntoView = scrollIntoView;
});

function renderPage() {
  render(
    <MemoryRouter initialEntries={["/help"]}>
      <HelpPage />
    </MemoryRouter>,
  );
}

describe("HelpPage", () => {
  it("scrolls to a topic without taking over the route hash", async () => {
    renderPage();
    const hash = window.location.hash;

    screen.getByRole("link", { name: "Reading the charts" }).click();

    await vi.waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
    expect(scrollIntoView).toHaveBeenCalledWith(
      expect.objectContaining({ block: "start" }),
    );
    expect(window.location.hash).toBe(hash);
    expect(document.getElementById("charts")).not.toBeNull();
  });

  it("clears the search so a filtered topic can be reached", async () => {
    renderPage();
    const input = screen.getByLabelText("Search");

    fireEvent.change(input, { target: { value: "sunburst" } });
    expect(document.getElementById("cleanup")).toBeNull();

    screen.getByRole("link", { name: "Cleaning safely" }).click();

    await vi.waitFor(() =>
      expect(document.getElementById("cleanup")).not.toBeNull(),
    );
    expect((input as HTMLInputElement).value).toBe("");
    expect(scrollIntoView).toHaveBeenCalled();
  });
});
