import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import type { ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { asProblem, unwrap, unwrapVoid } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusBadge } from "@/components/status/status-badge";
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
import { SelectField } from "@/components/ui/select";
import { formatDateTime } from "@/lib/format";
import { cn } from "@/lib/utils";

type Token = components["schemas"]["Token"];
type Team = components["schemas"]["Team"];

function formatTeamOption(team: Team, duplicateNames: ReadonlySet<string>): string {
  return duplicateNames.has(team.name) ? `${team.id.slice(-8)} · ${team.name}` : team.name;
}

const EXPIRY_DAYS: Record<string, number> = {
  "30d": 30,
  "90d": 90,
  "365d": 365,
};

export function TokensPage(): React.JSX.Element | null {
  const { apiClient, state, refreshMe } = useAuth();
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const teams = state.status === "authenticated" ? state.me.teams : [];

  const [createOpen, setCreateOpen] = useState(false);
  const [step, setStep] = useState<"form" | "reveal">("form");
  const [name, setName] = useState("");
  const [owner, setOwner] = useState("");
  const [expiry, setExpiry] = useState("never");
  const [customExpiry, setCustomExpiry] = useState("");
  const [nameError, setNameError] = useState<string | null>(null);
  const [expiryError, setExpiryError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [createProblem, setCreateProblem] = useState<ApiProblemError | null>(null);
  const [createdSecret, setCreatedSecret] = useState<string | null>(null);

  const [revokeTarget, setRevokeTarget] = useState<Token | null>(null);
  const [revoking, setRevoking] = useState(false);
  const [revokeProblem, setRevokeProblem] = useState<ApiProblemError | null>(null);

  const tokensQuery = useQuery({
    queryKey: queryKeys.tokens,
    queryFn: async () => {
      const tokens = unwrap(await apiClient.GET("/api/v1/tokens"));
      return { tokens, loadedAt: Date.now() };
    },
  });

  function resetCreate(): void {
    setStep("form");
    setName("");
    setOwner("");
    setExpiry("never");
    setCustomExpiry("");
    setNameError(null);
    setExpiryError(null);
    setCreating(false);
    setCreateProblem(null);
    setCreatedSecret(null);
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
    const trimmedName = name.trim();
    if (trimmedName.length === 0 || trimmedName.length > 100) {
      setNameError(t("tokens.name_error"));
      return;
    }
    setNameError(null);
    const selectedOwner = teams.some(({ team }) => team.id === owner) ? owner : "";
    let expiresAt: string | null = null;
    if (expiry === "custom") {
      const parsed = customExpiry.length > 0 ? Date.parse(customExpiry) : Number.NaN;
      if (!Number.isFinite(parsed) || parsed <= Date.now()) {
        setExpiryError(t("tokens.custom_expiry_error"));
        return;
      }
      expiresAt = new Date(parsed).toISOString();
    } else if (expiry !== "never") {
      const days = EXPIRY_DAYS[expiry];
      if (days !== undefined) {
        expiresAt = new Date(Date.now() + days * 24 * 60 * 60 * 1000).toISOString();
      }
    }
    setExpiryError(null);
    setCreating(true);
    setCreateProblem(null);
    try {
      const body: { name: string; expires_at?: string; team_id?: string } = {
        name: trimmedName,
      };
      if (selectedOwner !== "") {
        body.team_id = selectedOwner;
      }
      if (expiresAt !== null) {
        body.expires_at = expiresAt;
      }
      const created = unwrap(await apiClient.POST("/api/v1/tokens", { body }));
      setCreatedSecret(created.secret);
      setStep("reveal");
      void queryClient.invalidateQueries({ queryKey: queryKeys.tokens });
    } catch (caught) {
      const problemError = asProblem(caught);
      setCreateProblem(problemError);
      if (problemError.code === "not_found" && selectedOwner !== "") {
        void refreshMe();
        void queryClient.invalidateQueries({ queryKey: queryKeys.tokens });
      }
    } finally {
      setCreating(false);
    }
  }

  async function handleRevoke(): Promise<void> {
    if (revokeTarget === null) {
      return;
    }
    setRevoking(true);
    setRevokeProblem(null);
    try {
      unwrapVoid(
        await apiClient.DELETE("/api/v1/tokens/{id}", {
          params: { path: { id: revokeTarget.id } },
        }),
      );
      const revokedName = revokeTarget.name;
      setRevokeTarget(null);
      void queryClient.invalidateQueries({ queryKey: queryKeys.tokens });
      toast.success(t("tokens.revoked", { name: revokedName }));
    } catch (caught) {
      setRevokeProblem(asProblem(caught));
    } finally {
      setRevoking(false);
    }
  }

  const tokens: Token[] = tokensQuery.data?.tokens ?? [];
  const loadedAt = tokensQuery.data?.loadedAt ?? 0;
  const tokensProblem = tokensQuery.isError ? asProblem(tokensQuery.error) : null;
  const selectedOwner = teams.some(({ team }) => team.id === owner) ? owner : "";
  const duplicateNames = new Set(
    teams
      .map(({ team }) => team.name)
      .filter((teamName, index, names) => names.indexOf(teamName) !== names.lastIndexOf(teamName)),
  );

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <PageHeader
        title={t("tokens.title")}
        description={t("tokens.description")}
        actions={
          <Button
            onClick={() => {
              resetCreate();
              setCreateOpen(true);
              // The user can have joined a team in another client since the profile was loaded.
              void refreshMe();
            }}
          >
            {t("tokens.create")}
          </Button>
        }
      />

      {tokensQuery.isPending ? (
        <p role="status" className="body text-ink-muted">
          {t("tokens.loading")}
        </p>
      ) : tokensProblem !== null ? (
        <div className="flex flex-col gap-3">
          <ProblemAlert
            code={tokensProblem.code}
            detail={tokensProblem.detail}
            requestId={tokensProblem.requestId}
          />
          <div>
            <Button variant="secondary" onClick={() => void tokensQuery.refetch()}>
              {t("common.retry")}
            </Button>
          </div>
        </div>
      ) : tokens.length === 0 ? (
        <p className="caption text-ink-muted">{t("tokens.empty")}</p>
      ) : (
        <div
          data-scroll-region=""
          className="border-line bg-surface w-full max-w-full min-w-0 overflow-x-auto rounded-[var(--radius-md)] border"
        >
          <table className="w-full min-w-[640px] border-collapse text-left">
            <thead>
              <tr className="border-line border-b">
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("tokens.columns_name")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("tokens.columns_owner")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                  {t("tokens.columns_token")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 text-right font-normal">
                  {t("tokens.columns_expires")}
                </th>
                <th scope="col" className="eyebrow text-ink-faint px-4 py-2 text-right font-normal">
                  {t("tokens.columns_last_used")}
                </th>
                <th scope="col" aria-label={t("tokens.columns_actions")} className="px-4 py-2" />
              </tr>
            </thead>
            <tbody className="divide-line divide-y">
              {tokens.map((token) => {
                const expired =
                  token.expires_at !== null &&
                  token.expires_at !== undefined &&
                  Date.parse(token.expires_at) <= loadedAt;
                return (
                  <tr key={token.id}>
                    <td className="px-4 py-3">
                      <span className="body-strong text-ink wrap-anywhere">{token.name}</span>
                    </td>
                    <td className="px-4 py-3">
                      {token.team_name !== null && token.team_name !== undefined ? (
                        <span className="body text-ink wrap-anywhere">{token.team_name}</span>
                      ) : (
                        <span className="body text-ink-muted">{t("tokens.owner_personal")}</span>
                      )}
                    </td>
                    <td className="px-4 py-3">
                      <span className="label-mono text-ink-muted">{token.prefix}••••</span>
                    </td>
                    <td className="px-4 py-3 text-right">
                      {token.expires_at !== null && token.expires_at !== undefined ? (
                        <div className="flex flex-col items-end gap-1">
                          {expired ? (
                            <StatusBadge state="warn" label={t("tokens.expired")} />
                          ) : null}
                          <time
                            dateTime={token.expires_at}
                            className={cn("metric", expired ? "text-ink-muted" : "text-ink")}
                          >
                            {formatDateTime(token.expires_at)}
                          </time>
                        </div>
                      ) : (
                        <span className="metric text-ink">{t("common.never")}</span>
                      )}
                    </td>
                    <td className="px-4 py-3 text-right">
                      {token.last_used_at !== null && token.last_used_at !== undefined ? (
                        <time dateTime={token.last_used_at} className="metric text-ink">
                          {formatDateTime(token.last_used_at)}
                        </time>
                      ) : (
                        <span className="metric text-ink">{t("common.never")}</span>
                      )}
                    </td>
                    <td className="px-4 py-3 text-right">
                      <Button
                        variant="ghost"
                        size="sm"
                        className="text-danger"
                        onClick={() => {
                          setRevokeProblem(null);
                          setRevokeTarget(token);
                        }}
                      >
                        {t("tokens.revoke")}
                      </Button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <Dialog open={createOpen} onOpenChange={handleCreateOpenChange}>
        <DialogContent dismissible={step !== "reveal"}>
          {step === "form" ? (
            <form onSubmit={(event) => void handleCreate(event)}>
              <DialogHeader>
                <DialogTitle>{t("tokens.create_title")}</DialogTitle>
                <DialogDescription>{t("tokens.create_description")}</DialogDescription>
              </DialogHeader>
              <div className="flex flex-col gap-4">
                <Field
                  label={t("tokens.name_label")}
                  htmlFor="token-name"
                  placeholder={t("tokens.name_placeholder")}
                  help={t("tokens.name_help")}
                  error={nameError}
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  autoComplete="off"
                />
                <SelectField
                  label={t("tokens.owner_label")}
                  htmlFor="token-owner"
                  value={selectedOwner}
                  onChange={(event) => setOwner(event.target.value)}
                >
                  <option value="">{t("tokens.owner_personal")}</option>
                  {teams.map(({ team }) => (
                    <option key={team.id} value={team.id}>
                      {formatTeamOption(team, duplicateNames)}
                    </option>
                  ))}
                </SelectField>
                <SelectField
                  label={t("tokens.expiry_label")}
                  htmlFor="token-expiry"
                  value={expiry}
                  onChange={(event) => {
                    setExpiry(event.target.value);
                    setExpiryError(null);
                  }}
                >
                  <option value="never">{t("tokens.expiry_never")}</option>
                  <option value="30d">{t("tokens.expiry_30d")}</option>
                  <option value="90d">{t("tokens.expiry_90d")}</option>
                  <option value="365d">{t("tokens.expiry_365d")}</option>
                  <option value="custom">{t("tokens.expiry_custom")}</option>
                </SelectField>
                {expiry === "custom" ? (
                  <Field
                    label={t("tokens.custom_expiry_label")}
                    htmlFor="token-custom-expiry"
                    type="datetime-local"
                    error={expiryError}
                    value={customExpiry}
                    onChange={(event) => setCustomExpiry(event.target.value)}
                  />
                ) : null}
                {createProblem !== null ? (
                  <ProblemAlert
                    code={createProblem.code}
                    detail={createProblem.detail}
                    requestId={createProblem.requestId}
                  />
                ) : null}
              </div>
              <DialogFooter>
                <Button variant="secondary" onClick={() => handleCreateOpenChange(false)}>
                  {t("common.cancel")}
                </Button>
                <Button type="submit" disabled={creating}>
                  {creating ? t("tokens.creating") : t("tokens.create")}
                </Button>
              </DialogFooter>
            </form>
          ) : (
            <div className="flex flex-col gap-4">
              <DialogHeader>
                <DialogTitle>{t("tokens.reveal_title")}</DialogTitle>
                <DialogDescription>{t("tokens.reveal_warning")}</DialogDescription>
              </DialogHeader>
              <div className="flex flex-col gap-3">
                <StatusBadge state="warn" label={t("tokens.reveal_once")} />
                <code className="code border-line bg-raised text-ink block rounded-[var(--radius-md)] border p-3 break-all">
                  {createdSecret}
                </code>
                {createdSecret !== null ? <CopyButton value={createdSecret} /> : null}
              </div>
              <DialogFooter>
                <Button onClick={() => handleCreateOpenChange(false)}>{t("tokens.done")}</Button>
              </DialogFooter>
            </div>
          )}
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={revokeTarget !== null}
        onOpenChange={(next) => {
          if (!next) {
            setRevokeTarget(null);
          }
        }}
        title={t("tokens.revoke_title")}
        description={
          revokeTarget !== null
            ? t("tokens.revoke_description", {
                name: revokeTarget.name,
                prefix: `${revokeTarget.prefix}••••`,
              })
            : ""
        }
        confirmLabel={t("tokens.revoke")}
        pendingLabel={t("tokens.revoking")}
        pending={revoking}
        error={revokeProblem}
        onConfirm={handleRevoke}
      />
    </section>
  );
}
