import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useAuth } from "@/auth/auth-context";
import { StatusLayout } from "@/components/shell/status-layout";
import { Button } from "@/components/ui/button";

export function PendingPage(): React.JSX.Element | null {
  const { bootstrap, state, refreshMe, signOut } = useAuth();
  const { t } = useTranslation();
  const [refreshing, setRefreshing] = useState(false);
  const [stillPending, setStillPending] = useState(false);

  if (state.status !== "pending") {
    return null;
  }
  const me = state.me;

  async function handleCheck(): Promise<void> {
    setRefreshing(true);
    setStillPending(false);
    try {
      await refreshMe();
      // Any other outcome has replaced this page by now.
      setStillPending(true);
    } finally {
      setRefreshing(false);
    }
  }

  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <div className="flex flex-col gap-[var(--space-5)]">
        <div className="flex flex-col gap-1">
          <h1 className="heading-1 text-ink">{t("pending.title")}</h1>
          <p className="text-ink-muted text-[14px] leading-[22px]">{t("pending.body")}</p>
        </div>

        <div className="flex flex-col gap-2">
          <h2 className="eyebrow text-ink-faint">{t("pending.teams_title")}</h2>
          {me.teams.length > 0 ? (
            <ul className="divide-line border-line flex flex-col divide-y rounded-[var(--radius-sm)] border">
              {me.teams.map((membership) => (
                <li
                  key={membership.team.id}
                  className="text-ink px-3 py-2 text-[14px] leading-[22px]"
                >
                  {membership.team.name}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-ink-muted text-[12px] leading-[18px]">{t("pending.teams_empty")}</p>
          )}
        </div>

        <p role="status" className="text-ink-muted text-[12px] leading-[18px] empty:hidden">
          {stillPending ? t("pending.still_pending") : null}
        </p>

        <div className="flex flex-wrap gap-2">
          <Button onClick={() => void handleCheck()} disabled={refreshing}>
            {refreshing ? t("pending.checking_status") : t("pending.check_status")}
          </Button>
          <Button variant="secondary" onClick={() => void signOut()}>
            {t("auth.sign_out")}
          </Button>
        </div>
      </div>
    </StatusLayout>
  );
}
