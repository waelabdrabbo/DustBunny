import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Save, X } from "lucide-react";
import { describe, expect, it, vi } from "vitest";
import Button from "./Button";
import IconButton from "./IconButton";
import TextButton from "./TextButton";

describe("Button", () => {
  it("keeps the shared skin and variant classes", () => {
    render(
      <>
        <Button variant="primary">Save</Button>
        <Button variant="ghost" size="sm">
          Cancel
        </Button>
      </>,
    );

    expect(screen.getByRole("button", { name: "Save" })).toHaveClass(
      "button",
      "primary",
    );
    expect(screen.getByRole("button", { name: "Cancel" })).toHaveClass(
      "button",
      "ghost",
      "small",
    );
  });

  it("marks a pending action busy and blocks a second click", async () => {
    const onClick = vi.fn();
    render(
      <Button loading icon={<Save size={14} />} onClick={onClick}>
        Save
      </Button>,
    );

    const button = screen.getByRole("button", { name: "Save" });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute("aria-busy", "true");
    await userEvent.click(button);
    expect(onClick).not.toHaveBeenCalled();
  });

  it("renders the leading icon when idle", () => {
    render(<Button icon={<Save size={14} />}>Save</Button>);

    expect(screen.getByRole("button", { name: "Save" })).not.toHaveAttribute(
      "aria-busy",
    );
  });
});

describe("IconButton", () => {
  it("names an icon-only control", async () => {
    const onClick = vi.fn();
    render(
      <IconButton label="Close" size="sm" tone="danger" onClick={onClick}>
        <X size={14} />
      </IconButton>,
    );

    const button = screen.getByRole("button", { name: "Close" });
    expect(button).toHaveClass("icon-button", "tiny", "danger");
    await userEvent.click(button);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("TextButton", () => {
  it("stays a quiet inline action", () => {
    render(<TextButton>View history</TextButton>);

    expect(screen.getByRole("button", { name: "View history" })).toHaveClass(
      "text-button",
    );
  });
});
