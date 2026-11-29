import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import TextField from "./TextField";

describe("TextField", () => {
  it("names the input from the visible label", () => {
    render(<TextField label="Host" defaultValue="server.example.com" />);

    const input = screen.getByLabelText("Host");
    expect(input).toHaveClass("field");
    expect(input).toHaveValue("server.example.com");
  });

  it("keeps numeric entry LTR and hands the keypad hint", () => {
    render(<TextField label="Port" numeric value="22" onChange={() => {}} />);

    const input = screen.getByLabelText("Port");
    expect(input).toHaveAttribute("dir", "ltr");
    expect(input).toHaveAttribute("inputmode", "numeric");
  });

  it("stacks hint and error with the shared form row", () => {
    render(
      <TextField
        label="Password"
        hint="Used for this session only"
        error="Required"
        value=""
        onChange={() => {}}
      />,
    );

    expect(screen.getByText("Used for this session only")).toHaveClass(
      "field-hint",
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Required");
  });

  it("keeps a one-off input class without losing the field skin", () => {
    render(
      <TextField label="Key" className="danger" value="" onChange={() => {}} />,
    );

    expect(screen.getByLabelText("Key")).toHaveClass("field", "danger");
  });

  it("places a trailing action beside the input inside the same form row", () => {
    render(
      <TextField
        label="Key path"
        value=""
        onChange={() => {}}
        action={<button type="button">Browse</button>}
      />,
    );

    const input = screen.getByLabelText("Key path");
    expect(input.parentElement).toHaveClass("field-with-action");
    expect(screen.getByRole("button", { name: "Browse" })).toBeInTheDocument();
  });

  it("supports an inline field whose label is only an accessible name", () => {
    render(
      <TextField label="Folder path" hideLabel value="/" onChange={() => {}} />,
    );

    const input = screen.getByLabelText("Folder path");
    expect(input).toHaveClass("field");
    expect(input.closest("label")).toBeNull();
  });
});
