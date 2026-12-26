import { DropdownMenu as RadixDropdownMenu } from "radix-ui";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export const DropdownMenu = RadixDropdownMenu.Root;
export const DropdownMenuTrigger = RadixDropdownMenu.Trigger;

export function DropdownMenuContent({
  className,
  align = "start",
  sideOffset = 6,
  collisionPadding = 8,
  ...props
}: ComponentProps<typeof RadixDropdownMenu.Content>): React.JSX.Element {
  return (
    <RadixDropdownMenu.Portal>
      <RadixDropdownMenu.Content
        align={align}
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        className={cn(
          "border-line bg-surface text-ink z-50 max-h-(--radix-dropdown-menu-content-available-height) w-(--radix-dropdown-menu-trigger-width) min-w-52 overflow-y-auto rounded-[var(--radius-md)] border p-1 shadow-[var(--shadow-float)]",
          className,
        )}
        {...props}
      />
    </RadixDropdownMenu.Portal>
  );
}

export function DropdownMenuItem({
  className,
  ...props
}: ComponentProps<typeof RadixDropdownMenu.Item>): React.JSX.Element {
  return (
    <RadixDropdownMenu.Item
      className={cn(
        "ax-touch body data-[highlighted]:bg-raised [&_svg]:text-ink-muted flex h-[34px] cursor-pointer items-center gap-3 rounded-[var(--radius-sm)] px-3 outline-none select-none aria-[current=page]:font-medium",
        className,
      )}
      {...props}
    />
  );
}

export function DropdownMenuSeparator({
  className,
  ...props
}: ComponentProps<typeof RadixDropdownMenu.Separator>): React.JSX.Element {
  return (
    <RadixDropdownMenu.Separator className={cn("bg-line -mx-1 my-1 h-px", className)} {...props} />
  );
}
