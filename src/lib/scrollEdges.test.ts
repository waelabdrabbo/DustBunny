import { describe, expect, it, vi } from "vitest";
import installScrollEdges, {
  findFootScroller,
  SCROLL_EDGE_CAP,
  watchScrollFoot,
} from "./scrollEdges";

installScrollEdges();

function scroller(top: number, content = 0, viewport = 0) {
  const element = document.createElement("div");
  element.style.overflowY = "auto";
  document.body.append(element);
  Object.defineProperty(element, "scrollTop", {
    configurable: true,
    value: top,
    writable: true,
  });
  Object.defineProperty(element, "scrollHeight", {
    configurable: true,
    value: content,
  });
  Object.defineProperty(element, "clientHeight", {
    configurable: true,
    value: viewport,
  });
  return element;
}

function scrollTo(element: HTMLElement, top: number) {
  element.scrollTop = top;
  element.dispatchEvent(new Event("scroll"));
}

describe("scroll edges", () => {
  it("marks a scroller once it leaves its top and clears it on return", () => {
    const element = scroller(0);
    scrollTo(element, 12);
    expect(element.hasAttribute("data-scroll-edge")).toBe(true);
    expect(element.style.getPropertyValue("--scroll-top")).toBe("12px");

    scrollTo(element, 0);
    expect(element.hasAttribute("data-scroll-edge")).toBe(false);
    expect(element.style.getPropertyValue("--scroll-top")).toBe("");
  });

  it("caps the offset so a long scroll stops rewriting the style", () => {
    const element = scroller(0);
    scrollTo(element, 900);
    expect(element.style.getPropertyValue("--scroll-top")).toBe(
      `${SCROLL_EDGE_CAP}px`,
    );

    const spy = vi.spyOn(element.style, "setProperty");
    scrollTo(element, 1200);
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });

  it("leaves the bottom alone unless a selection bar closes the scroller", () => {
    const element = scroller(0, 1000, 400);
    scrollTo(element, 0);
    expect(element.style.getPropertyValue("--scroll-bottom")).toBe("");
    expect(element.hasAttribute("data-scroll-edge")).toBe(false);
  });

  it("fades the bottom of a scroller closed by a selection bar until its end", () => {
    const element = scroller(0, 1000, 400);
    const stop = watchScrollFoot(element);
    expect(element.hasAttribute("data-scroll-foot")).toBe(true);
    expect(element.hasAttribute("data-scroll-edge")).toBe(true);
    expect(element.style.getPropertyValue("--scroll-bottom")).toBe(
      `${SCROLL_EDGE_CAP}px`,
    );

    scrollTo(element, 590);
    expect(element.style.getPropertyValue("--scroll-bottom")).toBe("10px");

    scrollTo(element, 600);
    expect(element.style.getPropertyValue("--scroll-bottom")).toBe("");

    stop();
    expect(element.hasAttribute("data-scroll-foot")).toBe(false);
    expect(element.style.getPropertyValue("--scroll-bottom")).toBe("");
  });

  it("finds the scroller beside a bar without entering it", () => {
    const section = document.createElement("section");
    const head = document.createElement("header");
    const wrap = document.createElement("div");
    const list = document.createElement("div");
    list.style.overflowY = "auto";
    const inner = document.createElement("div");
    inner.style.overflowY = "auto";
    list.append(inner);
    wrap.append(list);
    const bar = document.createElement("div");
    section.append(head, wrap, bar);
    document.body.append(section);

    expect(findFootScroller(bar)).toBe(list);
  });

  it("attaches its listener once", () => {
    const spy = vi.spyOn(document, "addEventListener");
    installScrollEdges();
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});
