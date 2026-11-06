import { beforeEach, describe, expect, it } from "vitest";
import {
  clearRecentSearches,
  readRecentSearches,
  recordRecentSearch,
} from "./recentSearches";

beforeEach(() => localStorage.clear());

describe("recent searches", () => {
  it("records a query and reads it back", () => {
    recordRecentSearch("report ext:pdf", "scan");

    expect(readRecentSearches()).toEqual([
      { query: "report ext:pdf", source: "scan" },
    ]);
  });

  it("moves a repeated query to the front and dedupes it", () => {
    recordRecentSearch("photo", "scan");
    recordRecentSearch("archive", "scan");
    recordRecentSearch("Photo", "index");

    expect(readRecentSearches()).toEqual([
      { query: "Photo", source: "index" },
      { query: "archive", source: "scan" },
    ]);
  });

  it("keeps only the five most recent queries", () => {
    for (let index = 0; index < 6; index += 1) {
      recordRecentSearch(`query-${index}`, "scan");
    }

    expect(readRecentSearches().map((item) => item.query)).toEqual([
      "query-5",
      "query-4",
      "query-3",
      "query-2",
      "query-1",
    ]);
  });

  it("ignores blank and one-character entries", () => {
    expect(recordRecentSearch("  ", "scan")).toEqual([]);
    expect(recordRecentSearch(" a ", "scan")).toEqual([]);
  });

  it("drops malformed stored entries", () => {
    localStorage.setItem(
      "dustbunny.recentSearches",
      JSON.stringify([
        { query: "ok", source: "scan" },
        { query: "x", source: "scan" },
        { query: "elsewhere", source: "other" },
        { query: "indexed", source: "index" },
        "not an object",
      ]),
    );

    expect(readRecentSearches()).toEqual([
      { query: "ok", source: "scan" },
      { query: "indexed", source: "index" },
    ]);
  });

  it("starts clean after corrupt storage and can be cleared", () => {
    localStorage.setItem("dustbunny.recentSearches", "{not json");
    expect(readRecentSearches()).toEqual([]);

    recordRecentSearch("photo", "scan");
    clearRecentSearches();
    expect(readRecentSearches()).toEqual([]);
  });
});
