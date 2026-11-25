import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Rail, { RailHead } from "./Rail";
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
});
