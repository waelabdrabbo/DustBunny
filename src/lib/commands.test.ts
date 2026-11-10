import { afterEach, describe, expect, it, vi } from "vitest";
import { installCommands, resolveShortcut, runCommand } from "./commands";

function event(
  key: string,
  options: {
    meta?: boolean;
    ctrl?: boolean;
    alt?: boolean;
    shift?: boolean;
    target?: EventTarget | null;
    prevented?: boolean;
  } = {},
) {
  return {
    key,
    metaKey: options.meta ?? false,
    ctrlKey: options.ctrl ?? false,
    altKey: options.alt ?? false,
    shiftKey: options.shift ?? false,
    target: options.target ?? null,
    defaultPrevented: options.prevented ?? false,
  };
}

const mac = { platform: "macos" as const, modalOpen: false };
const win = { platform: "windows" as const, modalOpen: false };

describe("resolveShortcut", () => {
  it("maps Cmd shortcuts on macOS", () => {
    expect(resolveShortcut(event("k", { meta: true }), mac)).toBe("search");
    expect(resolveShortcut(event("n", { meta: true }), mac)).toBe("new-scan");
    expect(resolveShortcut(event("o", { meta: true }), mac)).toBe(
      "open-folder",
    );
    expect(resolveShortcut(event(",", { meta: true }), mac)).toBe("settings");
    expect(resolveShortcut(event("/", { meta: true }), mac)).toBe("shortcuts");
  });

  it("maps Ctrl shortcuts on Windows", () => {
    expect(resolveShortcut(event("k", { ctrl: true }), win)).toBe("search");
    expect(resolveShortcut(event("n", { ctrl: true }), win)).toBe("new-scan");
    expect(resolveShortcut(event("o", { ctrl: true }), win)).toBe(
      "open-folder",
    );
  });

  it("does not treat Ctrl as the macOS app modifier", () => {
    expect(resolveShortcut(event("k", { ctrl: true }), mac)).toBeNull();
  });

  it("respects an open modal", () => {
    expect(
      resolveShortcut(event("k", { meta: true }), { ...mac, modalOpen: true }),
    ).toBeNull();
    expect(resolveShortcut(event("?"), { ...mac, modalOpen: true })).toBeNull();
  });

  it("ignores single-key shortcuts while typing but allows Cmd+,", () => {
    const select = document.createElement("select");
    expect(resolveShortcut(event("?", { target: select }), mac)).toBeNull();
    expect(resolveShortcut(event("s", { target: select }), mac)).toBeNull();
    expect(
      resolveShortcut(event(",", { meta: true, target: select }), mac),
    ).toBe("settings");
  });

  it("supports F1 and ?", () => {
    expect(resolveShortcut(event("F1"), mac)).toBe("help");
    expect(resolveShortcut(event("?"), mac)).toBe("shortcuts");
  });

  it("ignores events already handled by a component", () => {
    expect(
      resolveShortcut(event("k", { meta: true, prevented: true }), mac),
    ).toBeNull();
  });
});

describe("command bus", () => {
  afterEach(() => installCommands({}));

  it("runs the installed handler", () => {
    const search = vi.fn();
    installCommands({ search });
    runCommand("search");
    expect(search).toHaveBeenCalledOnce();
  });

  it("is inert when a command has no handler", () => {
    installCommands({});
    expect(() => runCommand("settings")).not.toThrow();
  });
});
