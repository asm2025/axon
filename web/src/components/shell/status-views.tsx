import { useTranslation } from "react-i18next";
import type { ApiProblemError } from "@/api/problem";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusLayout } from "@/components/shell/status-layout";
import { Button } from "@/components/ui/button";

export function StatusLoading({ labelKey }: { labelKey: string }): React.JSX.Element {
  const { bootstrap } = useAuth();
  const { t } = useTranslation();
  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <p role="status" className="body text-ink-muted">
        {t(labelKey)}
      </p>
    </StatusLayout>
  );
}

export function StatusError({ error }: { error: ApiProblemError }): React.JSX.Element {
  const { bootstrap, refreshMe } = useAuth();
  const { t } = useTranslation();
  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <div className="flex flex-col gap-[var(--space-5)]">
        <h1 className="heading-1 text-ink">{t("auth.profile_error_title")}</h1>
        <ProblemAlert code={error.code} detail={error.detail} requestId={error.requestId} />
        <div>
          <Button onClick={() => void refreshMe()}>{t("common.retry")}</Button>
        </div>
      </div>
    </StatusLayout>
  );
}
