import type { Icon as PhosphorIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";

interface TrustNotice {
  icon: PhosphorIcon;
  label: string;
}

interface Props {
  icon: PhosphorIcon;
  note: string;
  /** An optional right-aligned assurance, e.g. "Local scans stay here". */
  trust?: TrustNotice;
  className?: string;
}

/** The closing line of a page: one note, optionally a trust notice beside it. */
export default function PageFooter({
  icon: Icon,
  note,
  trust,
  className,
}: Props) {
  const TrustIcon = trust?.icon;
  return (
    <footer className={cn("page-footer", className)}>
      <p className="page-footer-note">
        <Icon size={16} aria-hidden="true" />
        <span>{note}</span>
      </p>
      {trust && TrustIcon ? (
        <p className="page-footer-trust">
          <TrustIcon size={14} aria-hidden="true" />
          <span>{trust.label}</span>
        </p>
      ) : null}
    </footer>
  );
}
