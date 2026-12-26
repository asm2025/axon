import { X } from "lucide-react";
import { Dialog as RadixDialog } from "radix-ui";
import type { ComponentProps } from "react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/components/ui/use-return-focus";
import { cn } from "@/lib/utils";

export const Dialog = RadixDialog.Root;
export const DialogTrigger = RadixDialog.Trigger;
export const DialogClose = RadixDialog.Close;

export interface DialogContentProps extends ComponentProps<typeof RadixDialog.Content> {
  dismissible?: boolean;
}

export function DialogContent({
  className,
  children,
  dismissible = true,
  onEscapeKeyDown,
  onInteractOutside,
  onOpenAutoFocus,
  onCloseAutoFocus,
  ...props
}: DialogContentProps): React.JSX.Element {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  return (
    <RadixDialog.Portal>
      <RadixDialog.Overlay data-slot="dialog-overlay" className="fixed inset-0 z-40 bg-black/50" />
      <RadixDialog.Content
        aria-describedby={undefined}
        onOpenAutoFocus={(event) => {
          returnFocus.onOpenAutoFocus(event);
          onOpenAutoFocus?.(event);
        }}
        onCloseAutoFocus={(event) => {
          returnFocus.onCloseAutoFocus(event);
          onCloseAutoFocus?.(event);
        }}
        onEscapeKeyDown={(event) => {
          if (!dismissible) {
            event.preventDefault();
          }
          onEscapeKeyDown?.(event);
        }}
        onInteractOutside={(event) => {
          if (!dismissible) {
            event.preventDefault();
          }
          onInteractOutside?.(event);
        }}
        className={cn(
          "border-line bg-surface text-ink fixed top-1/2 left-1/2 z-50 max-h-[calc(100vh-2rem)] w-[calc(100vw-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-[var(--radius-md)] border p-4 shadow-[var(--shadow-float)] focus:outline-none min-[600px]:p-[var(--space-5)]",
          className,
        )}
        {...props}
      >
        {children}
        <RadixDialog.Close asChild>
          <button
            type="button"
            aria-label={t("common.close")}
            className="ax-touch text-ink-muted hover:text-ink focus-visible:outline-focus absolute top-2 right-2 flex h-8 w-8 items-center justify-center rounded-[var(--radius-sm)] focus-visible:outline-2"
          >
            <X size={16} strokeWidth={1.5} aria-hidden="true" />
          </button>
        </RadixDialog.Close>
      </RadixDialog.Content>
    </RadixDialog.Portal>
  );
}

export function DialogHeader({ className, ...props }: ComponentProps<"div">): React.JSX.Element {
  return <div className={cn("mb-4 flex flex-col gap-1 pr-8", className)} {...props} />;
}

export function DialogTitle({
  className,
  ...props
}: ComponentProps<typeof RadixDialog.Title>): React.JSX.Element {
  return (
    <RadixDialog.Title className={cn("heading-3 text-ink wrap-anywhere", className)} {...props} />
  );
}

export function DialogDescription({
  className,
  ...props
}: ComponentProps<typeof RadixDialog.Description>): React.JSX.Element {
  return (
    <RadixDialog.Description
      className={cn("body text-ink-muted wrap-anywhere", className)}
      {...props}
    />
  );
}

export function DialogFooter({ className, ...props }: ComponentProps<"div">): React.JSX.Element {
  return <div className={cn("mt-4 flex flex-wrap justify-end gap-2", className)} {...props} />;
}
