import { cn } from "@/lib/utils";

export type StatusState = "serving" | "ok" | "warn" | "down" | "idle";

const GLYPHS: Record<StatusState, string> = {
  serving: "◆",
  ok: "●",
  warn: "▲",
  down: "✕",
  idle: "○",
};

const COLORS: Record<StatusState, string> = {
  serving: "text-accent",
  ok: "text-success",
  warn: "text-warning",
  down: "text-danger",
  idle: "text-ink-faint",
};

export function StatusBadge({
  state,
  label,
  meta,
  className,
}: {
  state: StatusState;
  label: string;
  meta?: string;
  className?: string;
}): React.JSX.Element {
  return (
    <span className={cn("label-mono inline-flex items-center gap-1.5", className)}>
      <span aria-hidden="true" className={COLORS[state]}>
        {GLYPHS[state]}
      </span>
      <span className={state === "idle" ? "text-ink-muted" : COLORS[state]}>{label}</span>
      {meta ? <span className="text-ink-muted tabular-nums">{meta}</span> : null}
    </span>
  );
}
