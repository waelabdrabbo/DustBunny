import { describe, expect, it } from "vitest";
import { folderFilter } from "./search";

describe("folderFilter", () => {
  it("quotes a folder path so a space stays inside one filter", () => {
    expect(folderFilter("/Users/me/My Files")).toBe('in:"/Users/me/My Files"');
  });

  it("escapes quotes", () => {
    expect(folderFilter('/tmp/a"b')).toBe('in:"/tmp/a\\"b"');
  });

  it("escapes backslashes", () => {
    expect(folderFilter("C:\\Work")).toBe('in:"C:\\\\Work"');
  });

  it("escapes a backslash before a quote without doubling the escape", () => {
    expect(folderFilter('C:\\a"b')).toBe('in:"C:\\\\a\\"b"');
  });
});
