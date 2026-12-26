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
    <span className={cn("inline-flex items-center gap-1.5 text-[14px] leading-[22px]", className)}>
      <span aria-hidden="true" className={COLORS[state]}>
        {GLYPHS[state]}
      </span>
      <span className="text-ink">{label}</span>
      {meta ? <span className="metric text-ink-muted">{meta}</span> : null}
    </span>
  );
}
