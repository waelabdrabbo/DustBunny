import type { ReactNode } from "react";

/** A behind-the-scenes announcement for a change the eye already sees. */
export default function SrStatus({ children }: { children: ReactNode }) {
  return (
    <span className="sr-only" role="status">
      {children}
    </span>
  );
}
