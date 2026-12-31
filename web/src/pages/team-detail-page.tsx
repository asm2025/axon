import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronLeft } from "lucide-react";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { Link, useNavigate, useParams } from "react-router";
import { isGoneProblem, type ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { asProblem, unwrap, unwrapVoid } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusBadge } from "@/components/status/status-badge";
import { UserStatusBadge } from "@/components/status/user-status-badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { CopyButton } from "@/components/ui/copy-button";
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
import { formatDate, formatDateTime } from "@/lib/format";
import { buildInviteLink } from "@/lib/invite";

type TeamMember = components["schemas"]["TeamMember"];
type Invite = components["schemas"]["Invite"];

type ConfirmState =
  | { kind: "demote"; member: TeamMember }
  | { kind: "remove"; member: TeamMember }
  | { kind: "leave" }
  | { kind: "revoke-invite"; invite: Invite }
  | { kind: "delete-team" };

export function TeamDetailPage(): React.JSX.Element | null {
  const { teamId = "" } = useParams<{ teamId: string }>();
  const { bootstrap, state, apiClient, refreshMe } = useAuth();
  const { t } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  const [renameOpen, setRenameOpen] = useState(false);
  const [renameName, setRenameName] = useState("");
  const [renameError, setRenameError] = useState<string | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [renameProblem, setRenameProblem] = useState<ApiProblemError | null>(null);

  const [inviteOpen, setInviteOpen] = useState(false);
  const [inviteStep, setInviteStep] = useState<"form" | "reveal">("form");
  const [inviteEmail, setInviteEmail] = useState("");
  const [invitePending, setInvitePending] = useState(false);
  const [inviteProblem, setInviteProblem] = useState<ApiProblemError | null>(null);
  const [createdCode, setCreatedCode] = useState<string | null>(null);

  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [actionPending, setActionPending] = useState(false);
  const [actionProblem, setActionProblem] = useState<ApiProblemError | null>(null);
  const [makeOwnerPendingId, setMakeOwnerPendingId] = useState<string | null>(null);
  const [makeOwnerProblem, setMakeOwnerProblem] = useState<ApiProblemError | null>(null);

  const detailQuery = useQuery({
    queryKey: queryKeys.teamDetail(teamId),
    enabled: teamId.length > 0,
    queryFn: async () =>
      unwrap(await apiClient.GET("/api/v1/teams/{id}", { params: { path: { id: teamId } } })),
  });
  const detail = detailQuery.data;
  const isOwner = detail?.role === "owner";

  const invitesQuery = useQuery({
    queryKey: queryKeys.teamInvites(teamId),
    enabled: teamId.length > 0 && isOwner,
    queryFn: async () =>
      unwrap(
        await apiClient.GET("/api/v1/teams/{id}/invites", {
          params: { path: { id: teamId } },
        }),
      ),
  });

  if (state.status !== "authenticated") {
    return null;
  }
  const selfId = state.me.user.id;

  const backLink = (
    <div>
      <Link
        to="/teams"
        className="ax-touch body text-ink-muted hover:text-ink focus-visible:outline-focus inline-flex items-center gap-1 rounded-[var(--radius-xs)] underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-offset-2"
      >
        <ChevronLeft size={16} strokeWidth={1.5} aria-hidden="true" />
        {t("teams.back")}
      </Link>
    </div>
  );

  if (detailQuery.isPending) {
    return (
      <section className="flex flex-col gap-[var(--space-6)]">
        {backLink}
        <p role="status" className="body text-ink-muted">
          {t("teams.loading_detail")}
        </p>
      </section>
    );
  }

  const cached = detailQuery.data;
  const problem = detailQuery.isError ? asProblem(detailQuery.error) : null;
  if (problem !== null && (cached === undefined || isGoneProblem(problem))) {
    return (
      <section className="flex flex-col gap-[var(--space-6)]">
        {backLink}
        <ProblemAlert code={problem.code} detail={problem.detail} requestId={problem.requestId} />
        <div>
          <Button variant="secondary" onClick={() => void detailQuery.refetch()}>
            {t("common.retry")}
          </Button>
        </div>
      </section>
    );
  }

  if (cached === undefined) {
    return null;
  }
  const loaded = cached;

  const invalidateDetail = (withInvites: boolean) => {
    void queryClient.invalidateQueries({ queryKey: queryKeys.teamDetail(teamId) });
    if (withInvites) {
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamInvites(teamId) });
    }
  };

  function openRename(): void {
    setRenameName(loaded.team.name);
    setRenameError(null);
    setRenameProblem(null);
    setRenameOpen(true);
  }

  function handleRenameOpenChange(next: boolean): void {
    if (!next && renaming) {
      return;
    }
    if (!next) {
      setRenameProblem(null);
    }
    setRenameOpen(next);
  }

  async function handleRenameSubmit(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    const trimmed = renameName.trim();
    if (trimmed.length === 0 || trimmed.length > 100) {
      setRenameError(t("teams.name_error"));
      return;
    }
    setRenameError(null);
    setRenaming(true);
    setRenameProblem(null);
    try {
      unwrap(
        await apiClient.PATCH("/api/v1/teams/{id}", {
          params: { path: { id: teamId } },
          body: { name: trimmed },
        }),
      );
      setRenameOpen(false);
      void queryClient.invalidateQueries({ queryKey: queryKeys.teams });
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamDetail(teamId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.tokens });
      void refreshMe();
    } catch (caught) {
      setRenameProblem(asProblem(caught));
    } finally {
      setRenaming(false);
    }
  }

  function resetInvite(): void {
    setInviteStep("form");
    setInviteEmail("");
    setInvitePending(false);
    setInviteProblem(null);
    setCreatedCode(null);
  }

  function handleInviteOpenChange(next: boolean): void {
    if (!next && invitePending) {
      return;
    }
    if (!next) {
      resetInvite();
    }
    setInviteOpen(next);
  }

  async function handleInviteSubmit(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    const trimmedEmail = inviteEmail.trim();
    setInvitePending(true);
    setInviteProblem(null);
    try {
      const created = unwrap(
        await apiClient.POST("/api/v1/teams/{id}/invites", {
          params: { path: { id: teamId } },
          body: trimmedEmail.length > 0 ? { email: trimmedEmail } : {},
        }),
      );
      setCreatedCode(created.code);
      setInviteStep("reveal");
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamInvites(teamId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamDetail(teamId) });
    } catch (caught) {
      setInviteProblem(asProblem(caught));
    } finally {
      setInvitePending(false);
    }
  }

  function openConfirm(next: ConfirmState): void {
    setActionProblem(null);
    setConfirm(next);
  }

  function handleConfirmOpenChange(next: boolean): void {
    if (!next && actionPending) {
      return;
    }
    if (!next) {
      setConfirm(null);
      setActionProblem(null);
    }
  }

  async function handleMakeOwner(target: TeamMember): Promise<void> {
    setMakeOwnerProblem(null);
    setMakeOwnerPendingId(target.user_id);
    try {
      unwrapVoid(
        await apiClient.PATCH("/api/v1/teams/{id}/members/{user_id}", {
          params: { path: { id: teamId, user_id: target.user_id } },
          body: { role: "owner" },
        }),
      );
      invalidateDetail(true);
    } catch (caught) {
      setMakeOwnerProblem(asProblem(caught));
    } finally {
      setMakeOwnerPendingId(null);
    }
  }

  async function handleConfirm(): Promise<void> {
    if (confirm === null) {
      return;
    }
    setActionPending(true);
    setActionProblem(null);
    try {
      switch (confirm.kind) {
        case "demote": {
          unwrapVoid(
            await apiClient.PATCH("/api/v1/teams/{id}/members/{user_id}", {
              params: { path: { id: teamId, user_id: confirm.member.user_id } },
              body: { role: "member" },
            }),
          );
          setConfirm(null);
          if (confirm.member.user_id === selfId) {
            void queryClient.invalidateQueries({ queryKey: queryKeys.teams });
            void queryClient.invalidateQueries({ queryKey: queryKeys.teamDetail(teamId) });
            void refreshMe();
          } else {
            invalidateDetail(true);
          }
          break;
        }
        case "remove": {
          unwrapVoid(
            await apiClient.DELETE("/api/v1/teams/{id}/members/{user_id}", {
              params: { path: { id: teamId, user_id: confirm.member.user_id } },
            }),
          );
          setConfirm(null);
          invalidateDetail(true);
          break;
        }
        case "leave": {
          unwrapVoid(
            await apiClient.DELETE("/api/v1/teams/{id}/members/{user_id}", {
              params: { path: { id: teamId, user_id: selfId } },
            }),
          );
          setConfirm(null);
          void navigate("/teams");
          void queryClient.invalidateQueries({ queryKey: queryKeys.teams });
          void queryClient.invalidateQueries({ queryKey: queryKeys.tokens });
          void refreshMe();
          break;
        }
        case "revoke-invite": {
          unwrapVoid(
            await apiClient.DELETE("/api/v1/teams/{id}/invites/{invite_id}", {
              params: { path: { id: teamId, invite_id: confirm.invite.id } },
            }),
          );
          setConfirm(null);
          invalidateDetail(true);
          break;
        }
        case "delete-team": {
          unwrapVoid(
            await apiClient.DELETE("/api/v1/teams/{id}", {
              params: { path: { id: teamId } },
              body: { confirm_name: loaded.team.name },
            }),
          );
          setConfirm(null);
          void navigate("/teams");
          void queryClient.invalidateQueries({ queryKey: queryKeys.teams });
          void queryClient.invalidateQueries({ queryKey: queryKeys.tokens });
          void refreshMe();
          break;
        }
      }
    } catch (caught) {
      setActionProblem(asProblem(caught));
    } finally {
      setActionPending(false);
    }
  }

  const members = loaded.members;
  const invites: Invite[] = invitesQuery.data ?? [];
  const invitesProblem = invitesQuery.isError ? asProblem(invitesQuery.error) : null;
  const inviteLink =
    createdCode !== null ? buildInviteLink(bootstrap.auth.web_url, createdCode) : "";
  const confirmCopy = (() => {
    if (confirm === null) {
      return null;
    }
    switch (confirm.kind) {
      case "demote":
        return {
          title: t("teams.make_member_title"),
          description: t("teams.demote_description", {
            name: confirm.member.display_name,
            team: loaded.team.name,
          }),
          confirmLabel: t("teams.make_member"),
          pendingLabel: t("common.saving"),
          confirmValue: undefined as string | undefined,
          confirmInputLabel: undefined as string | undefined,
        };
      case "remove":
        return {
          title: t("teams.remove_title"),
          description: t("teams.remove_description", {
            name: confirm.member.display_name,
            team: loaded.team.name,
          }),
          confirmLabel: t("teams.remove"),
          pendingLabel: t("teams.removing"),
          confirmValue: undefined,
          confirmInputLabel: undefined,
        };
      case "leave":
        return {
          title: t("teams.leave_title"),
          description: t("teams.leave_description", { team: loaded.team.name }),
          confirmLabel: t("teams.leave"),
          pendingLabel: t("teams.leaving"),
          confirmValue: undefined,
          confirmInputLabel: undefined,
        };
      case "revoke-invite": {
        const who = confirm.invite.email ?? t("teams.anyone_with_link");
        return {
          title: t("teams.revoke_invite_title"),
          description: t("teams.revoke_invite_description", { who }),
          confirmLabel: t("teams.revoke"),
          pendingLabel: t("teams.revoking"),
          confirmValue: undefined,
          confirmInputLabel: undefined,
        };
      }
      case "delete-team":
        return {
          title: t("teams.delete_title"),
          description: t("teams.delete_description", { name: loaded.team.name }),
          confirmLabel: t("teams.delete_team"),
          pendingLabel: t("teams.deleting"),
          confirmValue: loaded.team.name,
          confirmInputLabel: t("teams.team_name"),
        };
    }
  })();

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      {backLink}
      <PageHeader
        title={loaded.team.name}
        actions={
          <>
            {isOwner ? (
              <Button variant="secondary" onClick={openRename}>
                {t("teams.rename")}
              </Button>
            ) : null}
            {isOwner ? (
              <Button
                onClick={() => {
                  resetInvite();
                  setInviteOpen(true);
                }}
              >
                {t("teams.invite_member")}
              </Button>
            ) : null}
            <Button variant="danger" onClick={() => openConfirm({ kind: "leave" })}>
              {t("teams.leave")}
            </Button>
          </>
        }
      />

      {problem !== null ? (
        <div className="flex flex-col gap-3">
          <ProblemAlert code={problem.code} detail={problem.detail} requestId={problem.requestId} />
          <div>
            <Button variant="secondary" onClick={() => void detailQuery.refetch()}>
              {t("common.retry")}
            </Button>
          </div>
        </div>
      ) : null}

      <div className="flex flex-col gap-3">
        <h2 className="eyebrow text-ink-muted">{t("teams.members_title")}</h2>
        {makeOwnerProblem !== null ? (
          <ProblemAlert
            code={makeOwnerProblem.code}
            detail={makeOwnerProblem.detail}
            requestId={makeOwnerProblem.requestId}
          />
        ) : null}
        <div
          data-scroll-region=""
          className="border-line bg-surface w-full max-w-full min-w-0 overflow-x-auto rounded-[var(--radius-md)] border"
        >
          <table className="w-full min-w-[640px] border-collapse text-left">
            <thead>
              <tr className="border-line border-b">
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("teams.columns_name")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("teams.columns_email")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("teams.columns_status")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("teams.columns_role")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 text-right font-normal">
                  {t("teams.columns_joined")}
                </th>
                {isOwner ? (
                  <th scope="col" aria-label={t("teams.columns_actions")} className="px-4 py-2" />
                ) : null}
              </tr>
            </thead>
            <tbody className="divide-line divide-y">
              {members.map((entry) => (
                <tr key={entry.user_id}>
                  <td className="px-4 py-3">
                    <span className="body-strong text-ink wrap-anywhere">{entry.display_name}</span>
                  </td>
                  <td className="px-4 py-3">
                    <span className="body text-ink-muted wrap-anywhere">{entry.email ?? "—"}</span>
                  </td>
                  <td className="px-4 py-3">
                    <UserStatusBadge status={entry.status} />
                  </td>
                  <td className="px-4 py-3">
                    <span className="label-mono text-ink-muted">
                      {t(`shell.role_${entry.role}`)}
                    </span>
                  </td>
                  <td className="px-4 py-3 text-right">
                    <span className="metric text-ink">{formatDate(entry.joined_at)}</span>
                  </td>
                  {isOwner ? (
                    <td className="px-4 py-3">
                      <div className="flex flex-wrap items-center justify-end gap-2">
                        {entry.role === "member" ? (
                          <Button
                            variant="secondary"
                            size="sm"
                            disabled={
                              entry.status !== "active" || makeOwnerPendingId === entry.user_id
                            }
                            title={
                              entry.status !== "active"
                                ? t("teams.make_owner_needs_active")
                                : undefined
                            }
                            onClick={() => void handleMakeOwner(entry)}
                          >
                            {makeOwnerPendingId === entry.user_id
                              ? t("common.saving")
                              : t("teams.make_owner")}
                          </Button>
                        ) : (
                          <Button
                            variant="secondary"
                            size="sm"
                            onClick={() => openConfirm({ kind: "demote", member: entry })}
                          >
                            {t("teams.make_member")}
                          </Button>
                        )}
                        {entry.user_id !== selfId ? (
                          <Button
                            variant="ghost"
                            size="sm"
                            className="text-danger"
                            onClick={() => openConfirm({ kind: "remove", member: entry })}
                          >
                            {t("teams.remove")}
                          </Button>
                        ) : null}
                      </div>
                    </td>
                  ) : null}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>

      {isOwner ? (
        <div className="flex flex-col gap-3">
          <h2 className="eyebrow text-ink-muted">{t("teams.open_invites_title")}</h2>
          {invitesQuery.isPending ? (
            <p role="status" className="body text-ink-muted">
              {t("teams.invites_loading")}
            </p>
          ) : invitesProblem !== null ? (
            <div className="flex flex-col gap-3">
              <ProblemAlert
                code={invitesProblem.code}
                detail={invitesProblem.detail}
                requestId={invitesProblem.requestId}
              />
              <div>
                <Button variant="secondary" onClick={() => void invitesQuery.refetch()}>
                  {t("common.retry")}
                </Button>
              </div>
            </div>
          ) : invites.length === 0 ? (
            <p className="caption text-ink-muted">{t("teams.invites_empty")}</p>
          ) : (
            <div
              data-scroll-region=""
              className="border-line bg-surface w-full max-w-full min-w-0 overflow-x-auto rounded-[var(--radius-md)] border"
            >
              <table className="w-full min-w-[560px] border-collapse text-left">
                <thead>
                  <tr className="border-line border-b">
                    <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                      {t("teams.columns_email")}
                    </th>
                    <th
                      scope="col"
                      className="eyebrow text-ink-faint px-4 py-2 text-right font-normal"
                    >
                      {t("teams.columns_expires")}
                    </th>
                    <th
                      scope="col"
                      className="eyebrow text-ink-faint px-4 py-2 text-right font-normal"
                    >
                      {t("teams.columns_created")}
                    </th>
                    <th scope="col" aria-label={t("teams.columns_actions")} className="px-4 py-2" />
                  </tr>
                </thead>
                <tbody className="divide-line divide-y">
                  {invites.map((invite) => (
                    <tr key={invite.id}>
                      <td className="px-4 py-3">
                        <span className="body text-ink wrap-anywhere">
                          {invite.email ?? t("teams.anyone_with_link")}
                        </span>
                      </td>
                      <td className="px-4 py-3 text-right">
                        <time dateTime={invite.expires_at} className="metric text-ink">
                          {formatDateTime(invite.expires_at)}
                        </time>
                      </td>
                      <td className="px-4 py-3 text-right">
                        <time dateTime={invite.created_at} className="metric text-ink">
                          {formatDateTime(invite.created_at)}
                        </time>
                      </td>
                      <td className="px-4 py-3 text-right">
                        <Button
                          variant="ghost"
                          size="sm"
                          className="text-danger"
                          onClick={() => openConfirm({ kind: "revoke-invite", invite })}
                        >
                          {t("teams.revoke")}
                        </Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      ) : null}

      {isOwner ? (
        <div className="flex flex-col gap-3">
          <h2 className="eyebrow text-ink-muted">{t("teams.danger_title")}</h2>
          <p className="caption text-ink-muted">{t("teams.delete_body")}</p>
          <div>
            <Button variant="danger" onClick={() => openConfirm({ kind: "delete-team" })}>
              {t("teams.delete_team")}
            </Button>
          </div>
        </div>
      ) : null}

      <Dialog open={renameOpen} onOpenChange={handleRenameOpenChange}>
        <DialogContent>
          <form onSubmit={(event) => void handleRenameSubmit(event)}>
            <DialogHeader>
              <DialogTitle>{t("teams.rename_title")}</DialogTitle>
              <DialogDescription>{t("teams.rename_description")}</DialogDescription>
            </DialogHeader>
            <div className="flex flex-col gap-4">
              <Field
                label={t("teams.team_name")}
                htmlFor="rename-team-name"
                error={renameError}
                value={renameName}
                onChange={(event) => setRenameName(event.target.value)}
                autoComplete="off"
              />
              {renameProblem !== null ? (
                <ProblemAlert
                  code={renameProblem.code}
                  detail={renameProblem.detail}
                  requestId={renameProblem.requestId}
                />
              ) : null}
            </div>
            <DialogFooter>
              <Button variant="secondary" onClick={() => handleRenameOpenChange(false)}>
                {t("common.cancel")}
              </Button>
              <Button type="submit" disabled={renaming}>
                {renaming ? t("common.saving") : t("common.save")}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      <Dialog open={inviteOpen} onOpenChange={handleInviteOpenChange}>
        <DialogContent dismissible={inviteStep !== "reveal"}>
          {inviteStep === "form" ? (
            <form onSubmit={(event) => void handleInviteSubmit(event)}>
              <DialogHeader>
                <DialogTitle>{t("teams.invite_title")}</DialogTitle>
                <DialogDescription>{t("teams.invite_description")}</DialogDescription>
              </DialogHeader>
              <div className="flex flex-col gap-4">
                <Field
                  label={t("teams.email_label")}
                  htmlFor="invite-email"
                  type="email"
                  help={t("teams.email_help")}
                  value={inviteEmail}
                  onChange={(event) => setInviteEmail(event.target.value)}
                  autoComplete="off"
                />
                {inviteProblem !== null ? (
                  <ProblemAlert
                    code={inviteProblem.code}
                    detail={inviteProblem.detail}
                    requestId={inviteProblem.requestId}
                  />
                ) : null}
              </div>
              <DialogFooter>
                <Button variant="secondary" onClick={() => handleInviteOpenChange(false)}>
                  {t("common.cancel")}
                </Button>
                <Button type="submit" disabled={invitePending}>
                  {invitePending ? t("teams.creating") : t("teams.create_invite")}
                </Button>
              </DialogFooter>
            </form>
          ) : (
            <div className="flex flex-col gap-4">
              <DialogHeader>
                <DialogTitle>{t("teams.invite_created_title")}</DialogTitle>
                <DialogDescription>{t("teams.invite_warning")}</DialogDescription>
              </DialogHeader>
              <div className="flex flex-col gap-3">
                <StatusBadge state="warn" label={t("teams.shown_once")} />
                <code className="code border-line bg-raised text-ink block rounded-[var(--radius-md)] border p-3 break-all">
                  {inviteLink}
                </code>
                <CopyButton value={inviteLink} />
              </div>
              <DialogFooter>
                <Button onClick={() => handleInviteOpenChange(false)}>{t("teams.done")}</Button>
              </DialogFooter>
            </div>
          )}
        </DialogContent>
      </Dialog>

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
        pending={actionPending}
        error={actionProblem}
        onConfirm={handleConfirm}
      />
    </section>
  );
}
