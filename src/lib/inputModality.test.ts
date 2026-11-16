import { describe, expect, it, vi } from "vitest";
import installInputModality from "./inputModality";

installInputModality();

function press(key: string) {
  document.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
}

function click() {
  document.dispatchEvent(new Event("pointerdown", { bubbles: true }));
}

describe("input modality", () => {
  it("stays quiet through a dialog closed from the keyboard", () => {
    click();
    press("Escape");
    press("Enter");
    expect(document.documentElement.dataset.input).toBe("pointer");
  });

  it("follows Tab, and a pointer press takes it back", () => {
    press("Tab");
    expect(document.documentElement.dataset.input).toBe("keyboard");

    click();
    expect(document.documentElement.dataset.input).toBe("pointer");
  });

  it("attaches its listeners once", () => {
    const spy = vi.spyOn(document, "addEventListener");
    installInputModality();
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});
