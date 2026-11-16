import { RefreshCw } from "lucide-react";
import Button from "./Button";

interface Props {
  /** The visible label, usually `common.retry`. */
  label: string;
  onClick: () => void;
  /** Page-level recovery uses the primary skin; an in-pane retry stays quiet. */
  primary?: boolean;
  disabled?: boolean;
  loading?: boolean;
}

/** The one "try again" control: one verb, one icon, two ranks. */
export default function RetryAction({
  label,
  onClick,
  primary = false,
  disabled,
  loading = false,
}: Props) {
  return (
    <Button
      type="button"
      variant={primary ? "primary" : "subtle"}
      size={primary ? "md" : "sm"}
      icon={<RefreshCw size={primary ? 14 : 13} aria-hidden="true" />}
      onClick={onClick}
      disabled={disabled}
      loading={loading}
    >
      {label}
    </Button>
  );
}
