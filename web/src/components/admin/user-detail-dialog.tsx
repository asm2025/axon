import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { isApiProblemError, isGoneProblem, type ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { asProblem, unwrap, unwrapVoid } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { UserStatusBadge } from "@/components/status/user-status-badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { formatDateTime } from "@/lib/format";

type UserRole = components["schemas"]["UserRole"];
type UserStatus = components["schemas"]["UserStatus"];

type ConfirmState = { kind: "disable" } | { kind: "role"; role: UserRole } | { kind: "delete" };

export function UserDetailDialog({
  userId,
  onOpenChange,
}: {
  userId: string | null;
  onOpenChange: (open: boolean) => void;
}): React.JSX.Element {
  return (
    <Dialog open={userId !== null} onOpenChange={onOpenChange}>
      {userId !== null ? (
        <UserDetailBody key={userId} userId={userId} onClose={() => onOpenChange(false)} />
      ) : null}
    </Dialog>
  );
}

function UserDetailBody({
  userId,
  onClose,
}: {
  userId: string;
  onClose: () => void;
}): React.JSX.Element {
  const { state, apiClient, refreshMe } = useAuth();
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const selfId = state.status === "authenticated" ? state.me.user.id : "";

  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [confirmPending, setConfirmPending] = useState(false);
  const [confirmProblem, setConfirmProblem] = useState<ApiProblemError | null>(null);
  const [actionPending, setActionPending] = useState<"approve" | "reenable" | null>(null);
  const [actionError, setActionError] = useState<ApiProblemError | null>(null);

  const detailQuery = useQuery({
    queryKey: queryKeys.adminUserDetail(userId),
    queryFn: async () =>
      unwrap(await apiClient.GET("/api/v1/admin/users/{id}", { params: { path: { id: userId } } })),
  });
  const detail = detailQuery.data;
  const invitedByIds =
    detail === undefined
      ? []
      : Array.from(
          new Set(
            detail.teams
              .map((membership) => membership.invited_by)
              .filter((value): value is string => typeof value === "string" && value.length > 0),
          ),
        );
  const inviterQueries = useQueries({
    queries: invitedByIds.map((inviterId) => ({
      queryKey: queryKeys.adminInviter(inviterId),
      queryFn: async () => {
        try {
          return unwrap(
            await apiClient.GET("/api/v1/admin/users/{id}", {
              params: { path: { id: inviterId } },
            }),
          );
        } catch (caught) {
          if (isApiProblemError(caught) && caught.status === 404) {
            return null;
          }
          throw caught;
        }
      },
    })),
  });
  const inviterNames = new Map<string, string>();
  invitedByIds.forEach((inviterId, index) => {
    const query = inviterQueries[index];
    if (query?.data !== undefined) {
      inviterNames.set(
        inviterId,
        query.data?.user.display_name ?? t("admin_users.unknown_inviter"),
      );
    } else if (query?.isError) {
      inviterNames.set(inviterId, t("admin_users.inviter_unavailable"));
    }
  });

  if (detailQuery.isPending) {
    return (
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{t("admin_users.detail_title")}</DialogTitle>
        </DialogHeader>
        <p role="status" className="body text-ink-muted">
          {t("admin_users.loading_user")}
        </p>
      </DialogContent>
    );
  }

  const loaded = detailQuery.data;
  const problem = detailQuery.isError ? asProblem(detailQuery.error) : null;
  if (problem !== null && (loaded === undefined || isGoneProblem(problem))) {
    return (
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{t("admin_users.detail_title")}</DialogTitle>
        </DialogHeader>
        <div className="flex flex-col gap-3">
          <ProblemAlert code={problem.code} detail={problem.detail} requestId={problem.requestId} />
          <div>
            <Button variant="secondary" onClick={() => void detailQuery.refetch()}>
              {t("common.retry")}
            </Button>
          </div>
        </div>
      </DialogContent>
    );
  }

  if (loaded === undefined) {
    return (
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{t("admin_users.detail_title")}</DialogTitle>
        </DialogHeader>
      </DialogContent>
    );
  }
  const user = loaded.user;

  async function invalidateAfterUserChange(): Promise<void> {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.adminUsersAll }),
      queryClient.invalidateQueries({ queryKey: queryKeys.adminOwnerlessTeamsAll }),
    ]);
    if (user.id === selfId) {
      await refreshMe();
    }
  }

  async function handleStatusChange(
    status: UserStatus,
    key: "approve" | "reenable",
  ): Promise<void> {
    setActionPending(key);
    setActionError(null);
    try {
      unwrap(
        await apiClient.PATCH("/api/v1/admin/users/{id}", {
          params: { path: { id: user.id } },
          body: { status },
        }),
      );
      await invalidateAfterUserChange();
    } catch (caught) {
      setActionError(asProblem(caught));
    } finally {
      setActionPending(null);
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
      if (confirm.kind === "disable") {
        unwrap(
          await apiClient.PATCH("/api/v1/admin/users/{id}", {
            params: { path: { id: user.id } },
            body: { status: "disabled" },
          }),
        );
        setConfirm(null);
        void invalidateAfterUserChange();
      } else if (confirm.kind === "role") {
        unwrap(
          await apiClient.PATCH("/api/v1/admin/users/{id}", {
            params: { path: { id: user.id } },
            body: { role: confirm.role },
          }),
        );
        setConfirm(null);
        void invalidateAfterUserChange();
      } else {
        unwrapVoid(
          await apiClient.DELETE("/api/v1/admin/users/{id}", {
            params: { path: { id: user.id } },
          }),
        );
        onClose();
        void queryClient.invalidateQueries({ queryKey: queryKeys.adminUserLists });
        void queryClient.invalidateQueries({ queryKey: queryKeys.adminPendingCount });
        void queryClient.invalidateQueries({ queryKey: queryKeys.adminOwnerlessTeamsAll });
      }
    } catch (caught) {
      setConfirmProblem(asProblem(caught));
    } finally {
      setConfirmPending(false);
    }
  }

  const confirmCopy = (() => {
    if (confirm === null) {
      return null;
    }
    if (confirm.kind === "disable") {
      return {
        title: t("admin_users.disable_title"),
        description: t("admin_users.disable_description", { name: user.display_name }),
        confirmLabel: t("admin_users.disable"),
        pendingLabel: t("admin_users.disabling"),
      };
    }
    if (confirm.kind === "role") {
      const toMember = confirm.role === "member";
      return {
        title: toMember ? t("admin_users.make_member_title") : t("admin_users.make_admin_title"),
        description: toMember
          ? t("admin_users.make_member_description", { name: user.display_name })
          : t("admin_users.make_admin_description", { name: user.display_name }),
        confirmLabel: toMember ? t("admin_users.make_member") : t("admin_users.make_admin"),
        pendingLabel: t("common.saving"),
      };
    }
    return {
      title: t("admin_users.delete_user_title"),
      description: t("admin_users.delete_user_description", { name: user.display_name }),
      confirmLabel: t("admin_users.delete_user"),
      pendingLabel: t("admin_users.deleting"),
    };
  })();

  const blockingTeams =
    confirmProblem?.code === "sole_team_owner" ? (confirmProblem.teams ?? []) : [];
  const errorExtra =
    blockingTeams.length > 0 ? (
      <div className="flex flex-col gap-2">
        <p className="caption text-ink-muted">{t("admin_users.sole_team_owner_guidance")}</p>
        <ul className="flex flex-col gap-1">
          {blockingTeams.map((teamId) => {
            const known = loaded.teams.find((membership) => membership.team.id === teamId);
            return (
              <li key={teamId}>
                {known ? (
                  <span className="body text-ink wrap-anywhere">{known.team.name}</span>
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
    <DialogContent className="max-w-xl">
      <DialogHeader>
        <DialogTitle>{user.display_name}</DialogTitle>
        <DialogDescription>{t("admin_users.detail_description")}</DialogDescription>
      </DialogHeader>
      <div className="flex flex-col gap-4">
        {problem !== null ? (
          <div className="flex flex-col gap-3">
            <ProblemAlert
              code={problem.code}
              detail={problem.detail}
              requestId={problem.requestId}
            />
            <div>
              <Button variant="secondary" onClick={() => void detailQuery.refetch()}>
                {t("common.retry")}
              </Button>
            </div>
          </div>
        ) : null}
        <dl className="border-line divide-line flex flex-col divide-y border-y">
          <div className="flex flex-wrap items-start justify-between gap-2 py-2">
            <dt className="eyebrow text-ink-faint">{t("admin_users.user_id")}</dt>
            <dd className="label-mono text-ink-muted text-right break-all">{user.id}</dd>
          </div>
          <div className="flex flex-wrap items-start justify-between gap-2 py-2">
            <dt className="eyebrow text-ink-faint">{t("admin_users.email")}</dt>
            <dd className="flex max-w-full flex-col items-end gap-0.5 text-right">
              <span className="body text-ink wrap-anywhere">{user.email ?? "—"}</span>
              <span className="caption text-ink-muted">
                {user.email_verified
                  ? t("admin_users.email_verified")
                  : t("admin_users.email_unverified")}
              </span>
            </dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 py-2">
            <dt className="eyebrow text-ink-faint">{t("admin_users.role")}</dt>
            <dd className="label-mono text-ink">{t(`shell.role_${user.role}`)}</dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 py-2">
            <dt className="eyebrow text-ink-faint">{t("admin_users.status")}</dt>
            <dd>
              <UserStatusBadge status={user.status} />
            </dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 py-2">
            <dt className="eyebrow text-ink-faint">{t("admin_users.created")}</dt>
            <dd className="metric text-ink">{formatDateTime(user.created_at)}</dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 py-2">
            <dt className="eyebrow text-ink-faint">{t("admin_users.last_seen")}</dt>
            <dd className="metric text-ink">
              {user.last_seen_at !== null && user.last_seen_at !== undefined
                ? formatDateTime(user.last_seen_at)
                : t("common.never")}
            </dd>
          </div>
        </dl>

        <div>
          <Link
            to={`/admin/audit?user=${user.id}`}
            className="ax-touch body text-ink focus-visible:outline-focus inline-flex items-center underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2"
          >
            {t("admin_users.view_audit")}
          </Link>
        </div>

        <div className="flex flex-col gap-2">
          <h3 className="eyebrow text-ink-muted">{t("admin_users.teams_title")}</h3>
          {loaded.teams.length === 0 ? (
            <p className="caption text-ink-muted">{t("admin_users.teams_empty")}</p>
          ) : (
            <ul className="divide-line border-line flex flex-col divide-y border-y">
              {loaded.teams.map((membership) => (
                <li key={membership.team.id} className="flex flex-col gap-0.5 py-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="body-strong text-ink wrap-anywhere">
                      {membership.team.name}
                    </span>
                    <span className="label-mono text-ink-muted">
                      {t(`shell.role_${membership.role}`)}
                    </span>
                  </div>
                  {membership.invited_by !== null && membership.invited_by !== undefined ? (
                    <p className="caption text-ink-muted">
                      {t("admin_users.invited_by")}{" "}
                      <span>{inviterNames.get(membership.invited_by) ?? t("common.loading")}</span>
                    </p>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </div>

        {actionError !== null ? (
          <ProblemAlert
            code={actionError.code}
            detail={actionError.detail}
            requestId={actionError.requestId}
          />
        ) : null}

        <div className="flex flex-wrap gap-2">
          {user.status === "pending" ? (
            <Button
              variant="secondary"
              disabled={actionPending !== null}
              onClick={() => void handleStatusChange("active", "approve")}
            >
              {actionPending === "approve" ? t("admin_users.approving") : t("admin_users.approve")}
            </Button>
          ) : null}
          {user.status === "disabled" ? (
            <Button
              variant="secondary"
              disabled={actionPending !== null}
              onClick={() => void handleStatusChange("active", "reenable")}
            >
              {actionPending === "reenable" ? t("common.saving") : t("admin_users.reenable")}
            </Button>
          ) : null}
          {user.status !== "disabled" ? (
            <Button variant="danger" onClick={() => openConfirm({ kind: "disable" })}>
              {t("admin_users.disable")}
            </Button>
          ) : null}
          {user.status !== "pending" ? (
            user.role === "admin" ? (
              <Button
                variant="secondary"
                onClick={() => openConfirm({ kind: "role", role: "member" })}
              >
                {t("admin_users.make_member")}
              </Button>
            ) : (
              <Button
                variant="secondary"
                onClick={() => openConfirm({ kind: "role", role: "admin" })}
              >
                {t("admin_users.make_admin")}
              </Button>
            )
          ) : null}
          {user.id !== selfId ? (
            <Button variant="danger" onClick={() => openConfirm({ kind: "delete" })}>
              {t("admin_users.delete_user")}
            </Button>
          ) : null}
        </div>
      </div>

      <ConfirmDialog
        open={confirm !== null}
        onOpenChange={handleConfirmOpenChange}
        title={confirmCopy?.title ?? ""}
        description={confirmCopy?.description ?? ""}
        confirmLabel={confirmCopy?.confirmLabel ?? ""}
        pendingLabel={confirmCopy?.pendingLabel ?? ""}
        pending={confirmPending}
        error={confirmProblem}
        errorExtra={errorExtra}
        onConfirm={handleConfirm}
      />
    </DialogContent>
  );
}
