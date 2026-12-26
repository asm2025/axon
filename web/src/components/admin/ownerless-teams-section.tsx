import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { asProblem, unwrap, unwrapVoid } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusBadge } from "@/components/status/status-badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Pagination } from "@/components/ui/pagination";

type OwnerlessTeamMember = components["schemas"]["OwnerlessTeamMember"];
type Team = components["schemas"]["Team"];

type ConfirmState =
  | { kind: "delete-team"; team: Team }
  | { kind: "remove-owner"; team: Team; member: OwnerlessTeamMember };

export function OwnerlessTeamsSection(): React.JSX.Element | null {
  const { apiClient, refreshMe } = useAuth();
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [page, setPage] = useState(1);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [confirmPending, setConfirmPending] = useState(false);
  const [confirmProblem, setConfirmProblem] = useState<ApiProblemError | null>(null);
  const [makeOwnerPending, setMakeOwnerPending] = useState<string | null>(null);
  const [pageProblem, setPageProblem] = useState<ApiProblemError | null>(null);

  const ownerlessQuery = useQuery({
    queryKey: queryKeys.adminOwnerlessTeams(page),
    queryFn: async () =>
      unwrap(
        await apiClient.GET("/api/v1/admin/teams/ownerless", {
          params: { query: { page, page_size: 20 } },
        }),
      ),
  });

  async function invalidateAfterChange(): Promise<void> {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.adminOwnerlessTeamsAll }),
      queryClient.invalidateQueries({ queryKey: queryKeys.adminUsersAll }),
    ]);
    await refreshMe();
  }

  async function handleMakeOwner(teamId: string, userId: string): Promise<void> {
    setPageProblem(null);
    setMakeOwnerPending(`${teamId}:${userId}`);
    try {
      unwrapVoid(
        await apiClient.POST("/api/v1/admin/teams/{id}/owners", {
          params: { path: { id: teamId } },
          body: { user_id: userId },
        }),
      );
      await invalidateAfterChange();
    } catch (caught) {
      setPageProblem(asProblem(caught));
    } finally {
      setMakeOwnerPending(null);
    }
  }

  function openConfirm(next: ConfirmState): void {
    setConfirmProblem(null);
    setConfirm(next);
  }

  function handleConfirmOpenChange(next: boolean): void {
    if (!next && confirmPending) {
      return;
    }
    if (!next) {
      setConfirm(null);
      setConfirmProblem(null);
    }
  }

  async function handleConfirm(): Promise<void> {
    if (confirm === null) {
      return;
    }
    setConfirmPending(true);
    setConfirmProblem(null);
    try {
      if (confirm.kind === "delete-team") {
        unwrapVoid(
          await apiClient.DELETE("/api/v1/admin/teams/{id}", {
            params: { path: { id: confirm.team.id } },
            body: { confirm_name: confirm.team.name },
          }),
        );
      } else {
        unwrapVoid(
          await apiClient.DELETE("/api/v1/admin/teams/{id}/owners/{user_id}", {
            params: { path: { id: confirm.team.id, user_id: confirm.member.user_id } },
          }),
        );
      }
      setConfirm(null);
      void invalidateAfterChange();
    } catch (caught) {
      setConfirmProblem(asProblem(caught));
    } finally {
      setConfirmPending(false);
    }
  }

  if (ownerlessQuery.isPending) {
    return null;
  }
  if (ownerlessQuery.isError) {
    const problem = asProblem(ownerlessQuery.error);
    return (
      <div className="flex flex-col gap-3">
        <ProblemAlert code={problem.code} detail={problem.detail} requestId={problem.requestId} />
        <div>
          <Button variant="secondary" onClick={() => void ownerlessQuery.refetch()}>
            {t("common.retry")}
          </Button>
        </div>
      </div>
    );
  }
  const data = ownerlessQuery.data;
  if (data.total === 0) {
    return null;
  }

  const confirmCopy = (() => {
    if (confirm === null) {
      return null;
    }
    if (confirm.kind === "delete-team") {
      return {
        title: t("admin_users.delete_team_title"),
        description: t("admin_users.delete_team_description", { name: confirm.team.name }),
        confirmLabel: t("admin_users.delete_team"),
        pendingLabel: t("admin_users.deleting"),
        confirmValue: confirm.team.name,
        confirmInputLabel: t("admin_users.team_name"),
      };
    }
    return {
      title: t("admin_users.remove_owner_title"),
      description: t("admin_users.remove_owner_description", {
        name: confirm.member.display_name,
        team: confirm.team.name,
      }),
      confirmLabel: t("admin_users.remove_owner"),
      pendingLabel: t("common.saving"),
      confirmValue: undefined as string | undefined,
      confirmInputLabel: undefined as string | undefined,
    };
  })();

  return (
    <section className="flex flex-col gap-3">
      <h2 className="eyebrow text-ink-muted">{t("admin_users.ownerless_title")}</h2>
      {pageProblem !== null ? (
        <ProblemAlert
          code={pageProblem.code}
          detail={pageProblem.detail}
          requestId={pageProblem.requestId}
        />
      ) : null}
      <div className="border-line bg-surface divide-line flex flex-col divide-y rounded-[var(--radius-md)] border">
        {data.items.map((item) => {
          const hasOwner = item.members.some((member) => member.role === "owner");
          return (
            <article key={item.team.id} className="flex flex-col gap-3 p-4">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="flex min-w-0 flex-col gap-0.5">
                  <h3 className="heading-3 text-ink wrap-anywhere">{item.team.name}</h3>
                  <span className="label-mono text-ink-muted break-all">{item.team.id}</span>
                </div>
                {hasOwner ? null : <StatusBadge state="warn" label={t("admin_users.no_owner")} />}
              </div>
              {item.members.length > 0 ? (
                <ul className="divide-line border-line flex flex-col divide-y border-y">
                  {item.members.map((member) => (
                    <li
                      key={member.user_id}
                      className="flex flex-wrap items-center justify-between gap-2 py-2"
                    >
                      <div className="flex min-w-0 flex-col">
                        <span className="body text-ink wrap-anywhere">{member.display_name}</span>
                        <span className="caption text-ink-muted wrap-anywhere">
                          {member.email ?? "—"}
                        </span>
                      </div>
                      <div className="flex items-center gap-2">
                        <span className="label-mono text-ink-muted">
                          {t(`shell.role_${member.role}`)}
                        </span>
                        {member.role === "owner" ? (
                          <Button
                            variant="secondary"
                            size="sm"
                            onClick={() =>
                              openConfirm({ kind: "remove-owner", team: item.team, member })
                            }
                          >
                            {t("admin_users.remove_owner")}
                          </Button>
                        ) : (
                          <Button
                            variant="secondary"
                            size="sm"
                            disabled={makeOwnerPending === `${item.team.id}:${member.user_id}`}
                            onClick={() => void handleMakeOwner(item.team.id, member.user_id)}
                          >
                            {makeOwnerPending === `${item.team.id}:${member.user_id}`
                              ? t("common.saving")
                              : t("admin_users.make_owner")}
                          </Button>
                        )}
                      </div>
                    </li>
                  ))}
                </ul>
              ) : null}
              {item.can_delete ? (
                <div>
                  <Button
                    variant="danger"
                    onClick={() => openConfirm({ kind: "delete-team", team: item.team })}
                  >
                    {t("admin_users.delete_team")}
                  </Button>
                </div>
              ) : (
                <p className="caption text-ink-muted">{t("admin_users.local_user_owns")}</p>
              )}
            </article>
          );
        })}
      </div>
      <Pagination
        page={data.page}
        pageSize={data.page_size}
        total={data.total}
        onPageChange={setPage}
      />
      <ConfirmDialog
        open={confirm !== null}
        onOpenChange={handleConfirmOpenChange}
        title={confirmCopy?.title ?? ""}
        description={confirmCopy?.description ?? ""}
        confirmLabel={confirmCopy?.confirmLabel ?? ""}
        pendingLabel={confirmCopy?.pendingLabel ?? ""}
        confirmValue={confirmCopy?.confirmValue}
        confirmInputLabel={confirmCopy?.confirmInputLabel}
        confirmInputPlaceholder={confirmCopy?.confirmValue}
        pending={confirmPending}
        error={confirmProblem}
        onConfirm={handleConfirm}
      />
    </section>
  );
}
