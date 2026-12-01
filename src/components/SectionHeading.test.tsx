import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Rail, { RailFooter, RailHead } from "./Rail";
import SectionHeading from "./SectionHeading";

describe("SectionHeading", () => {
  it("titles a section at the chosen level with its count", () => {
    render(<SectionHeading title="Issues" level={3} count="4 of 10" />);

    expect(
      screen.getByRole("heading", { level: 3, name: "Issues" }),
    ).toBeInTheDocument();
    expect(screen.getByText("4 of 10")).toHaveClass("section-count");
  });

  it("omits an empty count", () => {
    render(<SectionHeading title="Recent" count={undefined} />);

    expect(document.querySelector(".section-count")).toBeNull();
  });
});

describe("Rail", () => {
  it("is a named landmark headed by its total", () => {
    render(
      <Rail label="Categories">
        <RailHead eyebrow="Suggestions" value="12 GB" caption="40 items" />
      </Rail>,
    );

    const rail = screen.getByRole("complementary", { name: "Categories" });
    expect(rail).toHaveTextContent("Suggestions");
    expect(screen.getByText("12 GB")).toHaveClass("rail-panel-figure");
    expect(screen.getByText("40 items")).toBeInTheDocument();
  });

  it("sets rail-wide controls on the eyebrow's line, before the figure", () => {
    render(
      <Rail label="Categories">
        <RailHead
          eyebrow="Reclaimable"
          value="12 GB"
          actions={<button type="button">History</button>}
        />
      </Rail>,
    );

    const button = screen.getByRole("button", { name: "History" });
    const row = button.closest(".rail-panel-head-row");
    expect(row).toHaveTextContent("Reclaimable");
    expect(
      row!.compareDocumentPosition(screen.getByText("12 GB")) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("renders a pinned footer for rail scope and actions", () => {
    render(
      <Rail label="Categories">
        <RailHead eyebrow="Reclaimable" value="12 GB" />
        <RailFooter
          aria-label="Scan scope"
          actions={<button type="button">Scan again</button>}
        >
          <span>Home folder</span>
        </RailFooter>
      </Rail>,
    );

    const footer = screen.getByLabelText("Scan scope");
    expect(footer).toHaveClass("rail-panel-foot");
    expect(footer).toHaveTextContent("Home folder");
    expect(
      screen
        .getByRole("button", { name: "Scan again" })
        .closest(".rail-panel-foot-actions"),
    ).not.toBeNull();
  });
});
