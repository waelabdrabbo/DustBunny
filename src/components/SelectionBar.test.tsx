import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import "@/i18n";
import Button from "./Button";
import SelectionBar, {
  SelectionSummary,
  SelectionSummaryMark,
} from "./SelectionBar";

describe("SelectionBar", () => {
  it("marks the list it closes for a bottom fade, and only while mounted", () => {
    const { unmount } = render(
      <section>
        <div data-testid="list" style={{ overflowY: "auto" }} />
        <SelectionBar label="3 selected" />
      </section>,
    );
    const list = screen.getByTestId("list");
    expect(list).toHaveAttribute("data-scroll-foot");

    unmount();
    expect(list).not.toHaveAttribute("data-scroll-foot");
  });

  it("leaves the page alone when it floats as a sticky bar", () => {
    render(
      <section>
        <div data-testid="list" style={{ overflowY: "auto" }} />
        <SelectionBar sticky label="3 selected" />
      </section>,
    );
    expect(screen.getByTestId("list")).not.toHaveAttribute("data-scroll-foot");
  });

  it("shows a live count, figure and actions", () => {
    render(
      <SelectionBar label="3 selected" value="1.2 GB">
        <Button>Review cleanup</Button>
      </SelectionBar>,
    );

    expect(screen.getByText("3 selected")).toHaveAttribute(
      "aria-live",
      "polite",
    );
    expect(screen.getByText("1.2 GB").tagName).toBe("STRONG");
    expect(
      screen.getByRole("button", { name: "Review cleanup" }),
    ).toBeInTheDocument();
    expect(document.querySelector(".selection-bar")).not.toHaveClass(
      "is-sticky",
    );
    expect(document.querySelector(".selection-bar")).toHaveClass("is-compact");
    expect(
      document.querySelector(".selection-bar-figure")?.firstElementChild
        ?.textContent,
    ).toBe("1.2 GB");
  });

  it("carries the sticky modifier and a hint", () => {
    render(
      <SelectionBar
        sticky
        label="2 pending changes"
        hint="Select at least one item to review."
      >
        <Button>Review changes</Button>
      </SelectionBar>,
    );

    expect(document.querySelector(".selection-bar")).toHaveClass("is-sticky");
    expect(screen.getByText("Select at least one item to review.")).toHaveClass(
      "selection-bar-hint",
    );
  });

  it("puts the figure before its count when compact", () => {
    render(<SelectionBar density="compact" label="2 selected" value="4 GB" />);

    const figure = document.querySelector(".selection-bar-figure");
    expect(figure?.firstElementChild?.textContent).toBe("4 GB");
    expect(screen.getByText("2 selected")).toHaveAttribute(
      "aria-live",
      "polite",
    );
    expect(document.querySelector(".selection-bar-actions")).toBeNull();
  });

  it("shows only the hint while nothing can be selected", () => {
    render(<SelectionBar density="compact" hint="Open an app to choose." />);

    expect(document.querySelector(".selection-bar-figure")).toBeNull();
    expect(screen.getByText("Open an app to choose.")).toBeVisible();
  });

  it("shows running work in place of the figure and actions", () => {
    render(
      <SelectionBar
        label="2 pending changes"
        status={<span role="status">Restoring… 2 of 4</span>}
      >
        <Button type="button">Review</Button>
      </SelectionBar>,
    );

    expect(screen.getByRole("status")).toHaveTextContent("Restoring… 2 of 4");
    expect(screen.queryByText("2 pending changes")).toBeNull();
    expect(screen.queryByRole("button", { name: "Review" })).toBeNull();
  });

  it("summarizes selected items with all icons and the first two names", () => {
    render(
      <SelectionBar
        value="4.2 GB"
        hint={
          <SelectionSummary
            locale="en"
            items={[
              {
                id: "a",
                name: "Alpha",
                icon: <SelectionSummaryMark>A</SelectionSummaryMark>,
              },
              {
                id: "b",
                name: "Beta",
                icon: <SelectionSummaryMark>B</SelectionSummaryMark>,
              },
              {
                id: "c",
                name: "Gamma",
                icon: <SelectionSummaryMark>G</SelectionSummaryMark>,
              },
            ]}
          />
        }
      />,
    );

    expect(screen.getByText("Alpha, Beta")).toBeInTheDocument();
    expect(screen.getByText(/\+.*1.*more/)).toBeInTheDocument();
    expect(
      document.querySelectorAll(".selection-bar-summary-mark"),
    ).toHaveLength(3);
  });
});
