import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { layoutQueryKey, scanProgressKeys } from "./layoutQuery";

function seeded() {
  const client = new QueryClient();
  const plain = layoutQueryKey("scan", null, 4, 12, "allocated", null, null);
  const grouped = layoutQueryKey(
    "scan",
    null,
    4,
    12,
    "allocated",
    null,
    "extension",
  );
  const page = ["children", "scan", 7, "allocated", 0];
  const all = ["children", "scan", 7, "allocated", "all"];
  const filter = ["children", "scan", "filter", 7, "allocated", []];
  const other = layoutQueryKey("other", null, 4, 12, "allocated", null, null);
  for (const key of [plain, grouped, page, all, filter, other]) {
    client.setQueryData(key, {});
  }
  return { client, plain, grouped, page, all, filter };
}

describe("scanProgressKeys", () => {
  it("leaves grouped layouts and full lists out of an ordinary tick", () => {
    const { client, plain, page } = seeded();
    const keys = scanProgressKeys(client, "scan", false);
    expect(keys).toHaveLength(2);
    expect(keys).toContainEqual(plain);
    expect(keys).toContainEqual(page);
  });

  it("includes every query of the scan when a full refresh is due", () => {
    const { client, plain, grouped, page, all, filter } = seeded();
    const keys = scanProgressKeys(client, "scan", true);
    expect(keys).toHaveLength(5);
    for (const key of [plain, grouped, page, all, filter]) {
      expect(keys).toContainEqual(key);
    }
  });
});
