/**
 * Content that scrolls under a fixed header, toolbar, search field or
 * selection bar fades out instead of being cut. Scroll events do not bubble,
 * so one capture-phase listener sees every scroller: a scrolled one carries
 * `data-scroll-edge` and `--scroll-top` (its offset, capped), which the
 * stylesheet turns into a mask that grows over the first pixels of travel.
 * A scroller closed by a selection bar is marked `data-scroll-foot` and also
 * carries `--scroll-bottom`, the content still below it.
 */
export const SCROLL_EDGE_CAP = 64;

let installed = false;

const cap = (value: number) =>
  Math.min(Math.max(0, Math.round(value)), SCROLL_EDGE_CAP);

const px = (value: number) => (value > 0 ? `${value}px` : "");

function write(style: CSSStyleDeclaration, name: string, value: string) {
  if (value) style.setProperty(name, value);
  else style.removeProperty(name);
}

export function syncScrollEdge(element: Element): void {
  const style = (element as HTMLElement).style;
  if (!style) return;
  const top = px(cap(element.scrollTop));
  const bottom = element.hasAttribute("data-scroll-foot")
    ? px(cap(element.scrollHeight - element.clientHeight - element.scrollTop))
    : "";
  if (
    style.getPropertyValue("--scroll-top") === top &&
    style.getPropertyValue("--scroll-bottom") === bottom
  ) {
    return;
  }
  write(style, "--scroll-top", top);
  write(style, "--scroll-bottom", bottom);
  element.toggleAttribute("data-scroll-edge", Boolean(top || bottom));
}

function isScroller(element: Element): boolean {
  const overflow = getComputedStyle(element).overflowY;
  return overflow === "auto" || overflow === "scroll";
}

/** The scroll container beside `bar` in its parent, without entering lists. */
export function findFootScroller(bar: Element): HTMLElement | null {
  const visit = (element: Element, depth: number): HTMLElement | null => {
    for (const child of Array.from(element.children)) {
      if (child === bar || child.contains(bar)) continue;
      if (isScroller(child)) return child as HTMLElement;
      if (depth > 0) {
        const found = visit(child, depth - 1);
        if (found) return found;
      }
    }
    return null;
  };
  return bar.parentElement ? visit(bar.parentElement, 3) : null;
}

/**
 * Marks `scroller` as closed by a selection bar and keeps its bottom fade in
 * step with content that grows, shrinks or loads without a scroll event.
 */
export function watchScrollFoot(scroller: HTMLElement): () => void {
  scroller.setAttribute("data-scroll-foot", "");
  let frame = 0;
  const schedule = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      syncScrollEdge(scroller);
    });
  };
  syncScrollEdge(scroller);
  const resize =
    typeof ResizeObserver === "undefined" ? null : new ResizeObserver(schedule);
  resize?.observe(scroller);
  const mutations = new MutationObserver(schedule);
  mutations.observe(scroller, { childList: true, subtree: true });
  scroller.addEventListener("transitionend", schedule);
  return () => {
    if (frame) cancelAnimationFrame(frame);
    resize?.disconnect();
    mutations.disconnect();
    scroller.removeEventListener("transitionend", schedule);
    scroller.removeAttribute("data-scroll-foot");
    syncScrollEdge(scroller);
  };
}

export default function installScrollEdges(): void {
  if (installed) return;
  installed = true;

  document.addEventListener(
    "scroll",
    (event) => {
      if (event.target instanceof Element) syncScrollEdge(event.target);
    },
    { capture: true, passive: true },
  );
}
