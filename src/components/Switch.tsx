import type { ComponentPropsWithoutRef } from "react";
import * as SwitchPrimitive from "@radix-ui/react-switch";
import { cn } from "@/lib/format";

type SwitchProps = Omit<
  ComponentPropsWithoutRef<typeof SwitchPrimitive.Root>,
  "asChild" | "children"
>;

export default function Switch({ className, ...props }: SwitchProps) {
  return (
    <SwitchPrimitive.Root {...props} className={cn("switch", className)}>
      <SwitchPrimitive.Thumb className="switch-thumb" />
    </SwitchPrimitive.Root>
  );
}
