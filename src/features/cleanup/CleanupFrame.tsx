import type { ReactNode } from "react";

interface Props {
  /** The phase's own content, drawn on the surface the results fill. */
  children: ReactNode;
}

/**
 * The Cleanup surface before there are suggestions to pick from. The
 * categories arrive with the figures they hold, so nothing here previews them
 * until a scan has measured something.
 */
export default function CleanupFrame({ children }: Props) {
  return (
    <div className="cleanup-workspace">
      <section className="cleanup-ledger cleanup-ledger-stage">
        {children}
      </section>
    </div>
  );
}
