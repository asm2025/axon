import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useAuth } from "@/auth/auth-context";
import { StatusLayout } from "@/components/shell/status-layout";
import { RedeemInviteDialog } from "@/components/teams/redeem-invite-dialog";
import { Button } from "@/components/ui/button";

export function PendingPage(): React.JSX.Element | null {
  const { bootstrap, state, refreshMe, signOut } = useAuth();
  const { t } = useTranslation();
  const [refreshing, setRefreshing] = useState(false);
  const [stillPending, setStillPending] = useState(false);
  const [inviteOpen, setInviteOpen] = useState(false);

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
          <p className="text-ink-muted body">{t("pending.body")}</p>
        </div>

        <div className="flex flex-col gap-2">
          <h2 className="eyebrow text-ink-muted">{t("pending.teams_title")}</h2>
          {me.teams.length > 0 ? (
            <ul className="divide-line border-line flex flex-col divide-y border-y">
              {me.teams.map((membership) => (
                <li key={membership.team.id} className="text-ink body py-2 wrap-anywhere">
                  {membership.team.name}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-ink-muted caption">{t("pending.teams_empty")}</p>
          )}
        </div>

        <p role="status" className="text-ink-muted caption empty:hidden">
          {stillPending ? t("pending.still_pending") : null}
        </p>

        <div className="flex flex-wrap gap-2">
          <Button onClick={() => void handleCheck()} disabled={refreshing}>
            {refreshing ? t("pending.checking_status") : t("pending.check_status")}
          </Button>
          <Button variant="secondary" onClick={() => setInviteOpen(true)}>
            {t("pending.have_invite")}
          </Button>
          <Button variant="secondary" onClick={() => void signOut()}>
            {t("auth.sign_out")}
          </Button>
        </div>
        <RedeemInviteDialog
          open={inviteOpen}
          onOpenChange={setInviteOpen}
          onJoined={async (joined) => {
            await refreshMe();
            toast.success(t("pending.joined", { team: joined.team.name }));
          }}
        />
      </div>
    </StatusLayout>
  );
}
