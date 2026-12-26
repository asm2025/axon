import { Tooltip as RadixTooltip } from "radix-ui";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export function TooltipProvider({
  delayDuration = 300,
  ...props
}: ComponentProps<typeof RadixTooltip.Provider>): React.JSX.Element {
  return <RadixTooltip.Provider delayDuration={delayDuration} {...props} />;
}

export function Tooltip(props: ComponentProps<typeof RadixTooltip.Root>): React.JSX.Element {
  return <RadixTooltip.Root {...props} />;
}

export function TooltipTrigger(
  props: ComponentProps<typeof RadixTooltip.Trigger>,
): React.JSX.Element {
  return <RadixTooltip.Trigger {...props} />;
}

export function TooltipContent({
  className,
  sideOffset = 6,
  ...props
}: ComponentProps<typeof RadixTooltip.Content>): React.JSX.Element {
  return (
    <RadixTooltip.Portal>
      <RadixTooltip.Content
        sideOffset={sideOffset}
        className={cn(
          "border-line bg-surface text-ink z-50 rounded-[var(--radius-sm)] border px-2 py-1 text-[12px] leading-[18px] shadow-[var(--shadow-float)]",
          className,
        )}
        {...props}
      />
    </RadixTooltip.Portal>
  );
}
