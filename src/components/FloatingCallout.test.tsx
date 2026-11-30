import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import "@/i18n";
import type { FeedbackItem } from "@/lib/feedback";
import {
  installInteractionOrigin,
  interactionOrigin,
  resetInteractionOrigin,
} from "@/lib/interactionOrigin";
import FloatingCallout from "./FloatingCallout";

const saved = (origin: Element | null): FeedbackItem => ({
  id: 1,
  tone: "success",
  message: "Saved",
  origin,
});

function callout() {
  return document.querySelector<HTMLElement>(".floating-callout");
}

afterEach(() => resetInteractionOrigin());

describe("FloatingCallout", () => {
  it("points at the pressed control when it sits in the slot's section", async () => {
    const view = render(
      <section>
        <div>
          <button type="button">Save chart</button>
        </div>
        <FloatingCallout feedback={saved(null)} />
      </section>,
    );
    const button = screen.getByRole("button", { name: "Save chart" });
    view.rerender(
      <section>
        <div>
          <button type="button">Save chart</button>
        </div>
        <FloatingCallout feedback={{ ...saved(button), id: 2 }} />
      </section>,
    );
    await waitFor(() =>
      expect(callout()).toHaveAttribute("data-align", "center"),
    );
  });

  it("falls back to the element before it when the control is elsewhere", () => {
    const outside = document.createElement("button");
    document.body.append(outside);
    render(
      <section>
        <div>Toolbar</div>
        <FloatingCallout feedback={saved(outside)} />
      </section>,
    );
    expect(callout()).toHaveAttribute("data-align", "start");
    outside.remove();
  });

  it("ignores a row control pressed in another row", () => {
    const view = render(
      <ul>
        <li>
          <button type="button">Copy A</button>
        </li>
        <li>
          <span>Row B</span>
        </li>
      </ul>,
    );
    const other = screen.getByRole("button", { name: "Copy A" });
    view.rerender(
      <ul>
        <li>
          <button type="button">Copy A</button>
        </li>
        <li>
          <span>Row B</span>
          <FloatingCallout feedback={saved(other)} scope="anchor" />
        </li>
      </ul>,
    );
    expect(callout()).toHaveAttribute("data-align", "start");
  });
});

describe("interactionOrigin", () => {
  it("remembers the pressed control while it stays on screen", () => {
    installInteractionOrigin();
    const view = render(
      <button type="button">
        <span>Export</span>
      </button>,
    );
    fireEvent.pointerDown(screen.getByText("Export"));
    const button = screen.getByRole("button", { name: "Export" });
    expect(interactionOrigin()).toBe(button);

    view.unmount();
    expect(interactionOrigin()).toBeNull();
  });
});
