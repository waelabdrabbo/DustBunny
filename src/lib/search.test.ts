import { describe, expect, it } from "vitest";
import { folderSearchSeed } from "./search";

describe("folderSearchSeed", () => {
  it("quotes a folder path so a space stays inside one filter", () => {
    expect(folderSearchSeed("/Users/me/My Files")).toBe(
      'in:"/Users/me/My Files"',
    );
  });

  it("escapes quotes", () => {
    expect(folderSearchSeed('/tmp/a"b')).toBe('in:"/tmp/a\\"b"');
  });

  it("escapes backslashes", () => {
    expect(folderSearchSeed("C:\\Work")).toBe('in:"C:\\\\Work"');
  });

  it("escapes a backslash before a quote without doubling the escape", () => {
    expect(folderSearchSeed('C:\\a"b')).toBe('in:"C:\\\\a\\"b"');
  });
});
