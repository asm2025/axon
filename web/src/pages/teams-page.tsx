import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { Link, useNavigate } from "react-router";
import type { ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import { asProblem, unwrap } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { RedeemInviteDialog } from "@/components/teams/redeem-invite-dialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { formatDate } from "@/lib/format";
import { useIsMounted } from "@/lib/use-is-mounted";

export function TeamsPage(): React.JSX.Element {
  const { apiClient, refreshMe } = useAuth();
  const { t } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const isMounted = useIsMounted();

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState("");
  const [nameError, setNameError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [problem, setProblem] = useState<ApiProblemError | null>(null);
  const [inviteOpen, setInviteOpen] = useState(false);

  const teamsQuery = useQuery({
    queryKey: queryKeys.teams,
    queryFn: async () => unwrap(await apiClient.GET("/api/v1/teams")),
  });

  // The refreshes run behind the navigation: waiting for them could pull the user back from a page
  // they opened meanwhile.
  function openTeam(id: string): void {
    if (isMounted()) {
      void navigate(`/teams/${id}`);
    }
    void queryClient.invalidateQueries({ queryKey: queryKeys.teams });
    void refreshMe();
  }

  function resetCreate(): void {
    setName("");
    setNameError(null);
    setCreating(false);
    setProblem(null);
  }

  function handleCreateOpenChange(next: boolean): void {
    if (!next && creating) {
      return;
    }
    if (!next) {
      resetCreate();
    }
    setCreateOpen(next);
  }

  async function handleCreate(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    const trimmed = name.trim();
    if (trimmed.length === 0 || trimmed.length > 100) {
      setNameError(t("teams.name_error"));
      return;
    }
    setNameError(null);
    setCreating(true);
    setProblem(null);
    try {
      const created = unwrap(await apiClient.POST("/api/v1/teams", { body: { name: trimmed } }));
      setCreateOpen(false);
      resetCreate();
      openTeam(created.id);
    } catch (caught) {
      setProblem(asProblem(caught));
    } finally {
      setCreating(false);
    }
  }

  const teams = teamsQuery.data ?? [];
  const teamsProblem = teamsQuery.isError ? asProblem(teamsQuery.error) : null;

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <PageHeader
        title={t("teams.title")}
        description={t("teams.description")}
        actions={
          <>
            <Button variant="secondary" onClick={() => setInviteOpen(true)}>
              {t("teams.join_with_invite")}
            </Button>
            <Button
              onClick={() => {
                resetCreate();
                setCreateOpen(true);
              }}
            >
              {t("teams.create")}
            </Button>
          </>
        }
      />

      {teamsQuery.isPending ? (
        <p role="status" className="body text-ink-muted">
          {t("teams.loading")}
        </p>
      ) : teamsProblem !== null ? (
        <div className="flex flex-col gap-3">
          <ProblemAlert
            code={teamsProblem.code}
            detail={teamsProblem.detail}
            requestId={teamsProblem.requestId}
          />
          <div>
            <Button variant="secondary" onClick={() => void teamsQuery.refetch()}>
              {t("common.retry")}
            </Button>
          </div>
        </div>
      ) : teams.length === 0 ? (
        <p className="caption text-ink-muted">{t("teams.empty")}</p>
      ) : (
        <div
          data-scroll-region=""
          className="border-line bg-surface w-full max-w-full min-w-0 overflow-x-auto rounded-[var(--radius-md)] border"
        >
          <table className="w-full min-w-[480px] border-collapse text-left">
            <thead>
              <tr className="border-line border-b">
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("teams.columns_team")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("teams.columns_role")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 text-right font-normal">
                  {t("teams.columns_created")}
                </th>
              </tr>
            </thead>
            <tbody className="divide-line divide-y">
              {teams.map((membership) => (
                <tr key={membership.team.id}>
                  <td className="px-4 py-3">
                    <Link
                      to={`/teams/${membership.team.id}`}
                      className="ax-touch body-strong text-ink focus-visible:outline-focus inline-flex items-center wrap-anywhere underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2"
                    >
                      {membership.team.name}
                    </Link>
                  </td>
                  <td className="px-4 py-3">
                    <span className="label-mono text-ink-muted">
                      {t(`shell.role_${membership.role}`)}
                    </span>
                  </td>
                  <td className="px-4 py-3 text-right">
                    <span className="metric text-ink">
                      {formatDate(membership.team.created_at)}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <Dialog open={createOpen} onOpenChange={handleCreateOpenChange}>
        <DialogContent>
          <form onSubmit={(event) => void handleCreate(event)}>
            <DialogHeader>
              <DialogTitle>{t("teams.create_title")}</DialogTitle>
              <DialogDescription>{t("teams.create_description")}</DialogDescription>
            </DialogHeader>
            <div className="flex flex-col gap-4">
              <Field
                label={t("teams.team_name")}
                htmlFor="create-team-name"
                error={nameError}
                value={name}
                onChange={(event) => setName(event.target.value)}
                autoComplete="off"
              />
              {problem !== null ? (
                <ProblemAlert
                  code={problem.code}
                  detail={problem.detail}
                  requestId={problem.requestId}
                />
              ) : null}
            </div>
            <DialogFooter>
              <Button variant="secondary" onClick={() => handleCreateOpenChange(false)}>
                {t("common.cancel")}
              </Button>
              <Button type="submit" disabled={creating}>
                {creating ? t("teams.creating") : t("teams.create")}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      <RedeemInviteDialog
        open={inviteOpen}
        onOpenChange={setInviteOpen}
        onJoined={(joined) => openTeam(joined.team.id)}
      />
    </section>
  );
}
