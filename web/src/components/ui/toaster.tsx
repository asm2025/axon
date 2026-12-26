import type { ComponentProps } from "react";
import { Toaster as SonnerToaster } from "sonner";

export function Toaster(props: ComponentProps<typeof SonnerToaster>): React.JSX.Element {
  return (
    <SonnerToaster
      theme="system"
      toastOptions={{
        classNames: {
          toast:
            "rounded-[var(--radius-md)] border border-line bg-surface text-ink shadow-[var(--shadow-float)]",
          description: "text-ink-muted",
          actionButton: "bg-accent text-on-accent",
          cancelButton: "bg-raised text-ink border border-line",
        },
      }}
      {...props}
    />
  );
}
