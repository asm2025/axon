import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";

export function ProblemAlert({
  id,
  code,
  title,
  detail,
  requestId,
  className,
}: {
  id?: string;
  code: string;
  title?: string;
  detail?: string | null;
  requestId?: string | null;
  className?: string;
}): React.JSX.Element {
  const { t } = useTranslation();
  const message = title ?? t(`errors.${code}`, { defaultValue: t("errors.unknown") });

  return (
    <div
      id={id}
      role="alert"
      className={cn(
        "border-line bg-surface text-ink flex flex-col gap-2 rounded-[var(--radius-md)] border p-4",
        className,
      )}
    >
      <p className="body-strong flex items-start gap-2">
        <span aria-hidden="true" className="text-danger">
          ✕
        </span>
        <span>{message}</span>
      </p>
      {detail ? <p className="text-ink-muted caption">{detail}</p> : null}
      <p className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="label-mono text-ink-muted break-all">{code}</span>
        {requestId ? (
          <span className="label-mono text-ink-muted break-all">{requestId}</span>
        ) : null}
      </p>
    </div>
  );
}
