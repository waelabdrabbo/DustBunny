import { useEffect } from "react";
import { useFeedback } from "@/lib/feedback";
import type { CalloutAnchor, CalloutPlacement } from "./FloatingCallout";
import InlineFeedback from "./InlineFeedback";

interface Props {
  /** The named slot inside the current page or dialog. */
  anchor: string;
  className?: string;
  /** Where a success floats; by default under the control before the slot. */
  calloutAnchor?: CalloutAnchor;
  calloutPlacement?: CalloutPlacement;
}

/**
 * A section's own feedback line: the component that owns a control renders it
 * beside that control, so the result stays with the thing it concerns.
 */
export default function SectionFeedback({
  anchor,
  className,
  calloutAnchor,
  calloutPlacement,
}: Props) {
  const { section, dismissSection } = useFeedback();
  const feedback = section(anchor);
  useEffect(() => () => dismissSection(anchor), [anchor, dismissSection]);
  return (
    <InlineFeedback
      feedback={feedback}
      variant="section"
      anchor={calloutAnchor}
      placement={calloutPlacement}
      className={className}
      onDismiss={feedback ? () => dismissSection(anchor) : undefined}
    />
  );
}
