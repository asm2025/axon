import { useTranslation } from "react-i18next";
import type { ApiProblemError } from "@/api/problem";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusLayout } from "@/components/shell/status-layout";
import { Button } from "@/components/ui/button";

export function BootstrapErrorPage({
  error,
  onRetry,
}: {
  error: ApiProblemError;
  onRetry: () => void;
}): React.JSX.Element {
  const { t } = useTranslation();
  return (
    <StatusLayout>
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1">
          <h1 className="heading-1 text-ink">{t("bootstrap.error_title")}</h1>
          <p className="text-ink-muted text-[14px] leading-[22px]">{t("bootstrap.error_body")}</p>
        </div>
        <ProblemAlert code={error.code} detail={error.detail} requestId={error.requestId} />
        <div>
          <Button onClick={onRetry}>{t("common.retry")}</Button>
        </div>
      </div>
    </StatusLayout>
  );
}
