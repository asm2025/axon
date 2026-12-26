import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import type { ApiProblemError } from "@/api/problem";
import { asProblem, unwrapVoid } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Button } from "@/components/ui/button";
import { PageHeader } from "@/components/ui/page-header";
import { UserStatusBadge } from "@/components/status/user-status-badge";
import { formatDate, isSafeHttpUrl } from "@/lib/format";

export function ProfilePage(): React.JSX.Element | null {
  const { bootstrap, state, apiClient, signOut } = useAuth();
  const { t } = useTranslation();
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteProblem, setDeleteProblem] = useState<ApiProblemError | null>(null);

  if (state.status !== "authenticated") {
    return null;
  }
  const me = state.me;
  const isOidc = bootstrap.auth.mode === "oidc";
  const accountUrl = isOidc && isSafeHttpUrl(me.account_url) ? (me.account_url as string) : null;

  async function handleDelete(): Promise<void> {
    setDeleting(true);
    setDeleteProblem(null);
    try {
      unwrapVoid(
        await apiClient.DELETE("/api/v1/me", {
          body: { confirm_display_name: me.user.display_name },
        }),
      );
      setDeleteOpen(false);
      await signOut();
    } catch (caught) {
      setDeleteProblem(asProblem(caught));
    } finally {
      setDeleting(false);
    }
  }

  const blockingTeams =
    deleteProblem?.code === "sole_team_owner" ? (deleteProblem.teams ?? []) : [];
  const errorExtra =
    blockingTeams.length > 0 ? (
      <div className="flex flex-col gap-2">
        <p className="caption text-ink-muted">{t("profile.sole_team_owner_guidance")}</p>
        <ul className="flex flex-col gap-1">
          {blockingTeams.map((teamId) => {
            const known = me.teams.find((membership) => membership.team.id === teamId);
            return (
              <li key={teamId}>
                {known ? (
                  <Link
                    to={`/teams/${known.team.id}`}
                    onClick={() => setDeleteOpen(false)}
                    className="ax-touch body text-ink focus-visible:outline-focus inline-flex items-center underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2"
                  >
                    {known.team.name}
                  </Link>
                ) : (
                  <span className="label-mono text-ink-muted break-all">{teamId}</span>
                )}
              </li>
            );
          })}
        </ul>
      </div>
    ) : undefined;

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <PageHeader title={t("profile.title")} />

      {isOidc ? (
        <div className="flex flex-col gap-3">
          <h2 className="eyebrow text-ink-muted">{t("profile.identity_title")}</h2>
          <div className="border-line bg-surface rounded-[var(--radius-md)] border">
            <dl className="divide-line flex flex-col divide-y">
              <div className="flex flex-wrap items-start justify-between gap-2 px-4 py-3">
                <dt className="eyebrow text-ink-faint">{t("profile.name")}</dt>
                <dd className="body text-ink max-w-full text-right wrap-anywhere">
                  {me.user.display_name}
                </dd>
              </div>
              <div className="flex flex-wrap items-start justify-between gap-2 px-4 py-3">
                <dt className="eyebrow text-ink-faint">{t("profile.email")}</dt>
                <dd className="flex max-w-full flex-col items-end gap-0.5 text-right">
                  <span className="body text-ink wrap-anywhere">{me.user.email ?? "—"}</span>
                  <span className="caption text-ink-muted">
                    {me.user.email_verified
                      ? t("profile.email_verified")
                      : t("profile.email_unverified")}
                  </span>
                </dd>
              </div>
            </dl>
          </div>
          {accountUrl !== null ? (
            <div>
              <a
                href={accountUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="ax-touch body text-ink focus-visible:outline-focus inline-flex items-center underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2"
              >
                {t("profile.manage_account")}
              </a>
            </div>
          ) : null}
        </div>
      ) : (
        <div className="border-line bg-surface rounded-[var(--radius-md)] border p-4">
          <p className="body text-ink">{t("profile.api_key_body")}</p>
        </div>
      )}

      <div className="flex flex-col gap-3">
        <h2 className="eyebrow text-ink-muted">{t("profile.account_title")}</h2>
        <div className="border-line bg-surface rounded-[var(--radius-md)] border">
          <dl className="divide-line flex flex-col divide-y">
            <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
              <dt className="eyebrow text-ink-faint">{t("profile.role")}</dt>
              <dd className="label-mono text-ink">{t(`shell.role_${me.user.role}`)}</dd>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
              <dt className="eyebrow text-ink-faint">{t("profile.status")}</dt>
              <dd>
                <UserStatusBadge status={me.user.status} />
              </dd>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
              <dt className="eyebrow text-ink-faint">{t("profile.member_since")}</dt>
              <dd className="metric text-ink">{formatDate(me.user.created_at)}</dd>
            </div>
            <div className="flex flex-wrap items-start justify-between gap-2 px-4 py-3">
              <dt className="eyebrow text-ink-faint">{t("profile.teams")}</dt>
              <dd className="max-w-full">
                {me.teams.length > 0 ? (
                  <ul className="flex flex-col items-end gap-1">
                    {me.teams.map((membership) => (
                      <li key={membership.team.id} className="flex flex-wrap items-center gap-2">
                        <Link
                          to={`/teams/${membership.team.id}`}
                          className="ax-touch body text-ink focus-visible:outline-focus inline-flex items-center wrap-anywhere underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2"
                        >
                          {membership.team.name}
                        </Link>
                        <span className="label-mono text-ink-muted">
                          {t(`shell.role_${membership.role}`)}
                        </span>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <span className="caption text-ink-muted">{t("profile.teams_empty")}</span>
                )}
              </dd>
            </div>
          </dl>
        </div>
      </div>

      <div>
        <Button variant="secondary" onClick={() => void signOut()}>
          {t("auth.sign_out")}
        </Button>
      </div>

      {isOidc ? (
        <div className="flex flex-col gap-3">
          <h2 className="eyebrow text-ink-muted">{t("profile.danger_title")}</h2>
          <p className="caption text-ink-muted">{t("profile.delete_body")}</p>
          <div>
            <Button
              variant="danger"
              onClick={() => {
                setDeleteProblem(null);
                setDeleteOpen(true);
              }}
            >
              {t("profile.delete_account")}
            </Button>
          </div>
          <ConfirmDialog
            open={deleteOpen}
            onOpenChange={setDeleteOpen}
            title={t("profile.delete_title")}
            description={t("profile.delete_description")}
            confirmLabel={t("profile.delete_account")}
            pendingLabel={t("profile.deleting")}
            confirmValue={me.user.display_name}
            confirmInputLabel={t("profile.delete_input_label")}
            confirmInputPlaceholder={me.user.display_name}
            pending={deleting}
            error={deleteProblem}
            errorExtra={errorExtra}
            onConfirm={handleDelete}
          />
        </div>
      ) : null}
    </section>
  );
}
