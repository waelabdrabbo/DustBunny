import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import DisclosureItem from "./Disclosure";

function Entry({ detail = true }: { detail?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <ul>
      <DisclosureItem
        open={open}
        onToggle={() => setOpen((value) => !value)}
        summary={<span>Yesterday</span>}
      >
        {detail ? <p>Removed 3 items</p> : null}
      </DisclosureItem>
    </ul>
  );
}

describe("DisclosureItem", () => {
  it("toggles its detail and reports the state on the summary button", async () => {
    const user = userEvent.setup();
    render(<Entry />);
    const toggle = screen.getByRole("button", { name: "Yesterday" });

    expect(toggle).toHaveAttribute("aria-expanded", "false");
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Removed 3 items")).toBeInTheDocument();
  });

  it("cannot open without detail", () => {
    render(<Entry detail={false} />);
    const toggle = screen.getByRole("button", { name: "Yesterday" });

    expect(toggle).toBeDisabled();
    expect(toggle).not.toHaveAttribute("aria-expanded");
  });
});
