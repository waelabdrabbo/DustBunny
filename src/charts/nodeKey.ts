import type { HierarchyNode } from "d3-hierarchy";
import type { LayoutNode } from "@/lib/types";

/**
 * What a chart box or wedge stands for, independent of where it is drawn.
 *
 * A node keeps its id while the scan holds it, so a drill that moves it to
 * another ring or rectangle animates the move instead of replacing it. The
 * server's remainder nodes share one id, so they are keyed by the folder that
 * holds them.
 */
export function chartNodeKey(node: HierarchyNode<LayoutNode>): string {
  const parentId = node.parent?.data.id ?? -1;
  return node.data.is_other ? `other:${parentId}` : `node:${node.data.id}`;
}
