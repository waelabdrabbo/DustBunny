import * as Dialog from "@radix-ui/react-dialog";
import { XIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import IconButton from "./IconButton";

interface Props {
  size?: "md" | "sm";
  className?: string;
}

/** The one dialog dismiss control: a named X at the size the header expects. */
export default function DialogCloseButton({ size = "md", className }: Props) {
  const { t } = useTranslation();
  return (
    <Dialog.Close asChild>
      <IconButton
        type="button"
        size={size}
        className={className}
        label={t("common.close")}
        tooltip={false}
      >
        <XIcon size={size === "sm" ? 14 : 16} />
      </IconButton>
    </Dialog.Close>
  );
}
