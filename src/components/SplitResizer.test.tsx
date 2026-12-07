import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import SplitResizer from "./SplitResizer";

function setup(dir: "ltr" | "rtl", width = 340) {
  document.documentElement.dir = dir;
  const onChange = vi.fn();
  render(
    <SplitResizer
      width={width}
      label="Resize inspector"
      onChange={onChange}
      onReset={vi.fn()}
    />,
  );
  return {
    onChange,
    handle: screen.getByRole("separator", { name: "Resize inspector" }),
  };
}

afterEach(() => {
  document.documentElement.dir = "ltr";
});

describe("SplitResizer", () => {
  it("widens the inspector when the divider moves left in LTR", () => {
    const { handle, onChange } = setup("ltr");

    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(onChange).toHaveBeenLastCalledWith(356);

    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(onChange).toHaveBeenLastCalledWith(324);
  });

  it("mirrors the arrow keys in RTL", () => {
    const { handle, onChange } = setup("rtl");

    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(onChange).toHaveBeenLastCalledWith(324);

    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(onChange).toHaveBeenLastCalledWith(356);
  });

  it("follows the pointer in both directions", () => {
    const ltr = setup("ltr");
    fireEvent.pointerDown(ltr.handle, { pointerId: 1, clientX: 600 });
    fireEvent.pointerMove(ltr.handle, { pointerId: 1, clientX: 580 });
    expect(ltr.onChange).toHaveBeenLastCalledWith(360);
    cleanup();

    document.documentElement.dir = "rtl";
    const rtl = setup("rtl");
    fireEvent.pointerDown(rtl.handle, { pointerId: 2, clientX: 600 });
    fireEvent.pointerMove(rtl.handle, { pointerId: 2, clientX: 580 });
    expect(rtl.onChange).toHaveBeenLastCalledWith(320);
  });

  it("clamps a dragged or keyed width to the allowed range", () => {
    const { handle, onChange } = setup("ltr", 370);

    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(onChange).toHaveBeenLastCalledWith(380);
    fireEvent.keyDown(handle, { key: "End" });
    expect(onChange).toHaveBeenLastCalledWith(380);
    fireEvent.keyDown(handle, { key: "Home" });
    expect(onChange).toHaveBeenLastCalledWith(280);
  });
});
