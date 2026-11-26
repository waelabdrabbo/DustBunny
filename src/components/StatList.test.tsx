import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import StatList from "./StatList";

describe("StatList", () => {
  it("pairs each label with its value in a description list", () => {
    render(
      <StatList
        variant="figures"
        items={[
          { label: "Scanned", value: "12 GB" },
          { label: "Volume used", value: "Unknown", muted: true },
        ]}
      />,
    );

    const list = document.querySelector("dl.stat-list.is-figures");
    expect(list).not.toBeNull();
    const terms = within(list as HTMLElement).getAllByRole("term");
    expect(terms.map((term) => term.textContent)).toEqual([
      "Scanned",
      "Volume used",
    ]);
    expect(screen.getByText("Unknown")).toHaveClass("is-muted");
    expect(screen.getByText("12 GB")).not.toHaveClass("is-muted");
  });

  it("adds a quiet caption under a figure", () => {
    render(
      <StatList
        variant="figures"
        items={[
          { label: "On disk", value: "+402 MB", caption: "3.2 GB → 3.61 GB" },
        ]}
      />,
    );

    const caption = screen.getByText("3.2 GB → 3.61 GB");
    expect(caption).toHaveClass("stat-list-caption");
    expect(caption.tagName).toBe("DD");
  });
});
