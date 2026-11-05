import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import i18n from "@/i18n";
import TrendSparkline from "./TrendSparkline";

describe("TrendSparkline", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
  });

  it("names the span it draws", () => {
    render(<TrendSparkline values={[1_000, 3_000]} locale="en" />);

    const chart = screen.getByRole("img", { name: /Space over time/ });
    expect(chart.getAttribute("aria-label")).toContain("across");
  });

  it("draws nothing for a single run", () => {
    const { container } = render(
      <TrendSparkline values={[1_000]} locale="en" />,
    );

    expect(container.querySelector(".trend-sparkline")).toBeNull();
  });
});
