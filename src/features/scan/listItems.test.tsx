import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useFilterMatches } from "./listItems";

const apiMock = vi.hoisted(() => ({ scanFilter: vi.fn() }));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return { ...actual, api: { ...actual.api, ...apiMock } };
});

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

beforeEach(() => {
  apiMock.scanFilter.mockReset();
  apiMock.scanFilter.mockResolvedValue({
    hits: [
      {
        node_id: 4,
        parent_id: 2,
        name: "a.log",
        path: "/x/a.log",
        kind: "file",
        size: 10,
        allocated: 4096,
        mtime: 1,
        is_dir: false,
        score: 0,
      },
    ],
    total_matched: 3,
    truncated: true,
  });
});

describe("useFilterMatches", () => {
  it("walks the focus folder with the parsed clauses once typing settles", async () => {
    const { result } = renderHook(
      () => useFilterMatches("scan-1", 2, "*.log", "allocated", true),
      { wrapper },
    );

    await waitFor(() => expect(result.current.rows).toHaveLength(1));
    expect(apiMock.scanFilter).toHaveBeenCalledWith(
      "scan-1",
      2,
      [{ kind: "glob", negated: false, pattern: "*.log" }],
      "allocated",
    );
    expect(result.current.rows?.[0]).toMatchObject({
      id: 4,
      path: "/x/a.log",
      is_dir: false,
    });
    expect(result.current.total).toBe(3);
    expect(result.current.truncated).toBe(true);
  });

  it("stays off without a filter, when disabled, or on a synthetic node", async () => {
    const cases: [string, boolean, number][] = [
      ["", true, 2],
      ["*.log", false, 2],
      ["*.log", true, -1],
    ];
    for (const [expression, enabled, node] of cases) {
      const { result } = renderHook(
        () =>
          useFilterMatches("scan-1", node, expression, "allocated", enabled),
        { wrapper },
      );
      await new Promise((resolve) => setTimeout(resolve, 220));
      expect(result.current.rows).toBeNull();
      expect(result.current.total).toBeNull();
    }
    expect(apiMock.scanFilter).not.toHaveBeenCalled();
  });
});
