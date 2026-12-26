import { Dialog } from "radix-ui";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export function Sheet(props: ComponentProps<typeof Dialog.Root>): React.JSX.Element {
  return <Dialog.Root {...props} />;
}

export function SheetTrigger(props: ComponentProps<typeof Dialog.Trigger>): React.JSX.Element {
  return <Dialog.Trigger {...props} />;
}

export function SheetContent({
  className,
  children,
  ...props
}: ComponentProps<typeof Dialog.Content>): React.JSX.Element {
  return (
    <Dialog.Portal>
      <Dialog.Overlay className="fixed inset-0 z-40 bg-black/50" />
      <Dialog.Content
        aria-describedby={undefined}
        className={cn(
          "border-line bg-surface text-ink fixed inset-x-0 bottom-0 z-50 max-h-[85vh] overflow-y-auto rounded-t-[var(--radius-lg)] border-t p-4 shadow-[var(--shadow-float)] focus:outline-none",
          className,
        )}
        {...props}
      >
        {children}
      </Dialog.Content>
    </Dialog.Portal>
  );
}

export function SheetHeader({ className, ...props }: ComponentProps<"div">): React.JSX.Element {
  return (
    <div className={cn("mb-3 flex items-center justify-between gap-3", className)} {...props} />
  );
}

export function SheetTitle({
  className,
  ...props
}: ComponentProps<typeof Dialog.Title>): React.JSX.Element {
  return <Dialog.Title className={cn("heading-3 text-ink", className)} {...props} />;
}

export function SheetClose(props: ComponentProps<typeof Dialog.Close>): React.JSX.Element {
  return <Dialog.Close {...props} />;
}
