import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import SearchLauncher from "./SearchLauncher";

beforeEach(async () => {
  await i18n.changeLanguage("en");
  useAppStore.setState({ searchOpen: false, platform: "macos" });
});

describe("SearchLauncher", () => {
  it("names the search it opens and shows the platform shortcut", () => {
    render(<SearchLauncher />);

    const button = screen.getByRole("button", {
      name: "Search files and folders",
    });
    expect(button).toHaveAttribute("aria-haspopup", "dialog");
    expect(button).toHaveAttribute("aria-keyshortcuts", "Meta+K");
    expect(button).toHaveTextContent("⌘ K");
  });

  it("opens the overlay", () => {
    render(<SearchLauncher />);

    fireEvent.click(
      screen.getByRole("button", { name: "Search files and folders" }),
    );

    expect(useAppStore.getState().searchOpen).toBe(true);
  });

  it("uses Control on Windows and Linux", () => {
    useAppStore.setState({ platform: "windows" });
    render(<SearchLauncher />);

    const button = screen.getByRole("button", {
      name: "Search files and folders",
    });
    expect(button).toHaveAttribute("aria-keyshortcuts", "Control+K");
    expect(button).toHaveTextContent("Ctrl K");
  });
});
