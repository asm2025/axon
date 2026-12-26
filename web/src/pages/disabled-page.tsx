import { useTranslation } from "react-i18next";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusLayout } from "@/components/shell/status-layout";
import { Button } from "@/components/ui/button";

export function DisabledPage(): React.JSX.Element | null {
  const { bootstrap, state, signOut } = useAuth();
  const { t } = useTranslation();

  if (state.status !== "disabled") {
    return null;
  }
  const problem = state.problem;

  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <div className="flex flex-col gap-[var(--space-5)]">
        <h1 className="heading-1 text-ink">{t("disabled.title")}</h1>
        {problem !== null ? (
          <ProblemAlert code={problem.code} detail={problem.detail} requestId={problem.requestId} />
        ) : (
          <p className="text-ink-muted text-[14px] leading-[22px]">{t("disabled.body")}</p>
        )}
        <div>
          <Button variant="secondary" onClick={() => void signOut()}>
            {t("auth.sign_out")}
          </Button>
        </div>
      </div>
    </StatusLayout>
  );
}
