import type { CSSProperties, ComponentProps } from "react";
import { Toaster as SonnerToaster } from "sonner";
import { useTheme } from "@/theme/use-theme";

const TOASTER_STYLE = {
  "--normal-bg": "var(--surface)",
  "--normal-bg-hover": "var(--raised)",
  "--normal-border": "var(--line)",
  "--normal-border-hover": "var(--line-strong)",
  "--normal-text": "var(--ink)",
  "--success-bg": "var(--surface)",
  "--success-border": "var(--line)",
  "--success-text": "var(--ink)",
  "--info-bg": "var(--surface)",
  "--info-border": "var(--line)",
  "--info-text": "var(--ink)",
  "--warning-bg": "var(--surface)",
  "--warning-border": "var(--line)",
  "--warning-text": "var(--warning)",
  "--error-bg": "var(--surface)",
  "--error-border": "var(--line)",
  "--error-text": "var(--danger)",
  "--border-radius": "var(--radius-md)",
  fontFamily: "var(--font-sans)",
} as CSSProperties;

const TOAST_CLASSES = {
  toast: "rounded-[var(--radius-md)] border border-line bg-surface font-sans text-ink",
  description: "text-ink-muted",
  actionButton: "bg-accent text-on-accent",
  cancelButton: "bg-raised text-ink border border-line",
};

export function Toaster(props: ComponentProps<typeof SonnerToaster>): React.JSX.Element {
  const { resolved } = useTheme();
  return (
    <SonnerToaster
      {...props}
      theme={resolved}
      style={{ ...TOASTER_STYLE, ...props.style }}
      toastOptions={{ classNames: TOAST_CLASSES, ...props.toastOptions }}
    />
  );
}
