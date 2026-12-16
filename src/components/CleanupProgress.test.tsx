import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import i18n from "@/i18n";
import CleanupProgress from "./CleanupProgress";

describe("CleanupProgress", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
  });

  it("reports deleted entries for a permanent delete", () => {
    render(
      <CleanupProgress
        progress={{
          token: "token",
          done: 1_200,
          total: 76_018,
          unit: "entries",
        }}
      />,
    );

    expect(screen.getByRole("status")).toHaveTextContent(
      /Deleting.*1,200.*76,018.*entries…/,
    );
  });

  it("keeps the trash wording for item progress", () => {
    render(
      <CleanupProgress
        progress={{ token: "token", done: 2, total: 5, unit: "items" }}
      />,
    );

    expect(screen.getByRole("status")).toHaveTextContent(
      /Moved.*2.*5.*items to the Trash…/,
    );
  });

  it("stays on screen at the full count while the delete finishes", () => {
    render(
      <CleanupProgress
        progress={{ token: "token", done: 5, total: 5, unit: "entries" }}
      />,
    );

    expect(screen.getByRole("status")).toHaveTextContent(
      /Deleting.*5.*5.*entries…/,
    );
  });

  it("renders nothing without progress", () => {
    render(<CleanupProgress progress={null} />);

    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });
});
