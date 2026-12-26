import { cn } from "@/lib/utils";

export type AppEnv = "development" | "qa" | "production";

export function EnvChip({
  env,
  className,
}: {
  env: AppEnv;
  className?: string;
}): React.JSX.Element {
  return (
    <span
      className={cn(
        "label-mono border-line text-ink-muted inline-flex items-center gap-1 rounded-[var(--radius-xs)] border px-1.5 py-0.5",
        className,
      )}
    >
      {env === "production" ? (
        <span aria-hidden="true" className="text-warning">
          ▲
        </span>
      ) : null}
      <span>{env}</span>
    </span>
  );
}
