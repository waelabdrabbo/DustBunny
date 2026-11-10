import { describe, expect, it } from "vitest";
import {
  detectOs,
  isEditableTarget,
  isModalOpen,
  matchesModifier,
  modifierLabel,
  normalizeOs,
} from "./platform";

describe("normalizeOs", () => {
  it("maps Tauri, Node, and user-agent spellings", () => {
    expect(normalizeOs("macos")).toBe("macos");
    expect(normalizeOs("darwin")).toBe("macos");
    expect(normalizeOs("MacIntel")).toBe("macos");
    expect(normalizeOs("windows")).toBe("windows");
    expect(normalizeOs("Win32")).toBe("windows");
    expect(normalizeOs("linux")).toBe("linux");
    expect(normalizeOs("x86_64-unknown-linux-gnu")).toBe("linux");
    expect(normalizeOs("freebsd")).toBe("other");
  });
});

describe("modifier mapping", () => {
  it("uses Cmd on macOS and Ctrl elsewhere", () => {
    expect(modifierLabel("macos")).toBe("⌘");
    expect(modifierLabel("windows")).toBe("Ctrl");
    expect(modifierLabel("linux")).toBe("Ctrl");
  });

  it("does not accept Ctrl+Cmd shortcuts as the app modifier", () => {
    expect(matchesModifier({ metaKey: true, ctrlKey: true }, "macos")).toBe(
      false,
    );
    expect(matchesModifier({ metaKey: true, ctrlKey: false }, "macos")).toBe(
      true,
    );
    expect(matchesModifier({ metaKey: true, ctrlKey: false }, "windows")).toBe(
      false,
    );
    expect(matchesModifier({ metaKey: false, ctrlKey: true }, "windows")).toBe(
      true,
    );
  });
});

describe("editable targets", () => {
  it("treats inputs, selects, and editable content as typing", () => {
    const input = document.createElement("input");
    const select = document.createElement("select");
    const editable = document.createElement("div");
    editable.setAttribute("contenteditable", "true");
    const plain = document.createElement("button");
    const combobox = document.createElement("button");
    combobox.setAttribute("role", "combobox");
    expect(isEditableTarget(input)).toBe(true);
    expect(isEditableTarget(select)).toBe(true);
    expect(isEditableTarget(editable)).toBe(true);
    expect(isEditableTarget(combobox)).toBe(true);
    expect(isEditableTarget(plain)).toBe(false);
    expect(isEditableTarget(null)).toBe(false);
  });
});

describe("modal detection", () => {
  it("detects an open Radix dialog", () => {
    expect(isModalOpen()).toBe(false);
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    dialog.setAttribute("data-state", "open");
    document.body.appendChild(dialog);
    expect(isModalOpen()).toBe(true);
    dialog.remove();
  });

  it("detects an open confirmation dialog", () => {
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "alertdialog");
    dialog.setAttribute("data-state", "open");
    document.body.appendChild(dialog);
    expect(isModalOpen()).toBe(true);
    dialog.remove();
  });
});

describe("detectOs", () => {
  it("prefers the bootstrap data attribute", () => {
    document.documentElement.dataset.platform = "windows";
    expect(detectOs()).toBe("windows");
    delete document.documentElement.dataset.platform;
  });
});
