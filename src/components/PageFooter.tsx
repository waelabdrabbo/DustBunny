import { cn } from "@/lib/format";

interface Props {
  note: string;
  /** An optional right-aligned assurance, e.g. "Local scans stay here". */
  trust?: string;
  className?: string;
}

/** The closing line of a page: one note, optionally a trust notice beside it. */
export default function PageFooter({ note, trust, className }: Props) {
  return (
    <footer className={cn("page-footer", className)}>
      <p className="page-footer-note">
        <span>{note}</span>
      </p>
      {trust ? (
        <p className="page-footer-trust">
          <span>{trust}</span>
        </p>
      ) : null}
    </footer>
  );
}
