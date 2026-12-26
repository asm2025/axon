import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { copyText } from "@/lib/format";
import { cn } from "@/lib/utils";

type CopyState = "idle" | "copied" | "failed";

export function CopyButton({
  value,
  label,
  copiedLabel,
  size = "sm",
  variant = "ghost",
  className,
}: {
  value: string;
  label?: string;
  copiedLabel?: string;
  size?: "default" | "sm" | "icon";
  variant?: "primary" | "secondary" | "ghost" | "danger";
  className?: string;
}): React.JSX.Element {
  const { t } = useTranslation();
  const [state, setState] = useState<CopyState>("idle");

  useEffect(() => {
    if (state === "idle") {
      return;
    }
    const id = window.setTimeout(() => setState("idle"), 3000);
    return () => window.clearTimeout(id);
  }, [state]);

  async function handleCopy(): Promise<void> {
    const ok = await copyText(value);
    setState(ok ? "copied" : "failed");
  }

  const status =
    state === "copied"
      ? (copiedLabel ?? t("common.copied"))
      : state === "failed"
        ? t("common.copy_failed")
        : "";

  return (
    <span className={cn("inline-flex items-center gap-2", className)}>
      <Button type="button" variant={variant} size={size} onClick={() => void handleCopy()}>
        {label ?? t("common.copy")}
      </Button>
      {state !== "idle" ? (
        <span
          role="status"
          className={cn("caption", state === "failed" ? "text-danger" : "text-ink-muted")}
        >
          {status}
        </span>
      ) : null}
    </span>
  );
}
