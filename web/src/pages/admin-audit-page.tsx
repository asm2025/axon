import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";
import { queryKeys, type AdminAuditParams } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { asProblem, unwrap } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Pagination } from "@/components/ui/pagination";
import { SelectField } from "@/components/ui/select";
import { formatDateTime, isUuid } from "@/lib/format";

type AuditKind = components["schemas"]["AuditKind"];

type RangeOption = "all" | "1h" | "24h" | "7d" | "30d" | "custom";

const PAGE_SIZE = 50;

const AUDIT_KINDS: readonly AuditKind[] = [
  "user_provisioned",
  "bootstrap_admin_granted",
  "user_approved",
  "user_disabled",
  "user_enabled",
  "role_changed",
  "user_deleted",
  "gateway_token_created",
  "gateway_token_revoked",
  "team_created",
  "team_renamed",
  "team_deleted",
  "team_invite_created",
  "team_invite_revoked",
  "team_member_joined",
  "team_member_removed",
  "team_member_left",
  "team_role_changed",
  "provider_key_created",
  "provider_key_rotated",
  "provider_key_deleted",
  "provider_enabled",
  "provider_disabled",
];

const AUDIT_META: Record<AuditKind, { glyph: string; className: string }> = {
  user_provisioned: { glyph: "○", className: "text-ink-faint" },
  bootstrap_admin_granted: { glyph: "●", className: "text-success" },
  user_approved: { glyph: "●", className: "text-success" },
  user_disabled: { glyph: "✕", className: "text-danger" },
  user_enabled: { glyph: "●", className: "text-success" },
  role_changed: { glyph: "▲", className: "text-warning" },
  user_deleted: { glyph: "✕", className: "text-danger" },
  gateway_token_created: { glyph: "●", className: "text-success" },
  gateway_token_revoked: { glyph: "✕", className: "text-danger" },
  team_created: { glyph: "●", className: "text-success" },
  team_renamed: { glyph: "▲", className: "text-warning" },
  team_deleted: { glyph: "✕", className: "text-danger" },
  team_invite_created: { glyph: "●", className: "text-success" },
  team_invite_revoked: { glyph: "▲", className: "text-warning" },
  team_member_joined: { glyph: "●", className: "text-success" },
  team_member_removed: { glyph: "✕", className: "text-danger" },
  team_member_left: { glyph: "▲", className: "text-warning" },
  team_role_changed: { glyph: "▲", className: "text-warning" },
  provider_key_created: { glyph: "●", className: "text-success" },
  provider_key_rotated: { glyph: "▲", className: "text-warning" },
  provider_key_deleted: { glyph: "✕", className: "text-danger" },
  provider_enabled: { glyph: "●", className: "text-success" },
  provider_disabled: { glyph: "✕", className: "text-danger" },
};

const RANGE_OPTIONS: RangeOption[] = ["all", "1h", "24h", "7d", "30d", "custom"];
const PRESET_MS: Partial<Record<RangeOption, number>> = {
  "1h": 60 * 60 * 1000,
  "24h": 24 * 60 * 60 * 1000,
  "7d": 7 * 24 * 60 * 60 * 1000,
  "30d": 30 * 24 * 60 * 60 * 1000,
};

function computePresetFrom(ms: number): string {
  return new Date(Date.now() - ms).toISOString();
}

function AuditId({
  label,
  id,
}: {
  label: string;
  id: string | null | undefined;
}): React.JSX.Element | null {
  if (id === null || id === undefined) {
    return null;
  }
  return (
    <span className="flex flex-wrap items-baseline gap-x-1.5">
      <span className="caption text-ink-muted">{label}</span>
      <span className="label-mono text-ink-muted break-all">{id}</span>
    </span>
  );
}

export function AdminAuditPage(): React.JSX.Element {
  const { apiClient } = useAuth();
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [searchParams] = useSearchParams();

  const [kind, setKind] = useState<"" | AuditKind>("");
  const [range, setRange] = useState<RangeOption>("all");
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [customFrom, setCustomFrom] = useState("");
  const [customTo, setCustomTo] = useState("");
  const [customError, setCustomError] = useState<string | null>(null);
  const [userIdInput, setUserIdInput] = useState(() => searchParams.get("user") ?? "");
  const [appliedUser, setAppliedUser] = useState(() => {
    const raw = searchParams.get("user") ?? "";
    return isUuid(raw) ? raw : "";
  });
  const [userError, setUserError] = useState<string | null>(() => {
    const raw = searchParams.get("user") ?? "";
    return raw.length > 0 && !isUuid(raw) ? t("admin_audit.user_error") : null;
  });
  const [page, setPage] = useState(1);

  function selectRange(next: RangeOption): void {
    setRange(next);
    setPage(1);
    setCustomError(null);
    if (next === "custom") {
      setFrom("");
      setTo("");
      applyCustom(customFrom, customTo);
      return;
    }
    if (next === "all") {
      setFrom("");
      setTo("");
      return;
    }
    const ms = PRESET_MS[next];
    setFrom(ms !== undefined ? computePresetFrom(ms) : "");
    setTo("");
  }

  function applyCustom(fromRaw: string, toRaw: string): void {
    const fromMs = fromRaw.length > 0 ? Date.parse(fromRaw) : Number.NaN;
    const toMs = toRaw.length > 0 ? Date.parse(toRaw) : Number.NaN;
    if (Number.isFinite(fromMs) && Number.isFinite(toMs) && fromMs >= toMs) {
      setCustomError(t("admin_audit.range_error"));
      return;
    }
    setCustomError(null);
    setFrom(Number.isFinite(fromMs) ? new Date(fromMs).toISOString() : "");
    setTo(Number.isFinite(toMs) ? new Date(toMs).toISOString() : "");
    setPage(1);
  }

  function handleApplyFilters(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    const trimmed = userIdInput.trim();
    if (trimmed.length > 0 && !isUuid(trimmed)) {
      setUserError(t("admin_audit.user_error"));
      return;
    }
    setUserError(null);
    setAppliedUser(trimmed);
    setPage(1);
  }

  function handleClearFilters(): void {
    setKind("");
    setRange("all");
    setFrom("");
    setTo("");
    setCustomFrom("");
    setCustomTo("");
    setCustomError(null);
    setUserIdInput("");
    setAppliedUser("");
    setUserError(null);
    setPage(1);
  }

  function handleRefresh(): void {
    const ms = PRESET_MS[range];
    if (ms !== undefined) {
      const nextFrom = computePresetFrom(ms);
      if (nextFrom !== from) {
        setFrom(nextFrom);
        setTo("");
        return;
      }
      setFrom(nextFrom);
      setTo("");
    }
    void queryClient.invalidateQueries({ queryKey: queryKeys.adminAuditAll });
  }

  const auditParams: AdminAuditParams = {
    kind,
    from,
    to,
    user: appliedUser,
    page,
    page_size: PAGE_SIZE,
  };
  const auditQuery = useQuery({
    queryKey: queryKeys.adminAudit(auditParams),
    queryFn: async () =>
      unwrap(
        await apiClient.GET("/api/v1/admin/audit", {
          params: {
            query: {
              ...(kind !== "" ? { kind } : {}),
              ...(from !== "" ? { from } : {}),
              ...(to !== "" ? { to } : {}),
              ...(appliedUser !== "" ? { user: appliedUser } : {}),
              page,
              page_size: PAGE_SIZE,
            },
          },
        }),
      ),
  });

  const events = auditQuery.data?.items ?? [];
  const auditProblem = auditQuery.isError ? asProblem(auditQuery.error) : null;

  function detailText(details: unknown): string {
    if (typeof details !== "object" || details === null || Array.isArray(details)) {
      return "";
    }
    const record = details as Record<string, unknown>;
    const parts: string[] = [];
    if (typeof record.from === "string" && typeof record.to === "string") {
      parts.push(t("admin_audit.details_change", { from: record.from, to: record.to }));
    }
    if (typeof record.status === "string") {
      parts.push(t("admin_audit.details_status", { status: record.status }));
    }
    if (typeof record.provider === "string") {
      parts.push(t("admin_audit.details_provider", { provider: record.provider }));
    }
    return parts.join(" · ");
  }

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <PageHeader title={t("admin_audit.title")} description={t("admin_audit.description")} />

      <form onSubmit={handleApplyFilters} className="flex flex-col gap-4">
        <div className="flex flex-wrap items-end gap-3">
          <div className="min-w-[200px] flex-1">
            <SelectField
              label={t("admin_audit.kind_label")}
              htmlFor="audit-kind"
              value={kind}
              onChange={(event) => {
                setKind(event.target.value as "" | AuditKind);
                setPage(1);
              }}
            >
              <option value="">{t("admin_audit.kind_all")}</option>
              {AUDIT_KINDS.map((option) => (
                <option key={option} value={option}>
                  {option}
                </option>
              ))}
            </SelectField>
          </div>
          <div className="flex flex-col gap-1.5">
            <span className="caption text-ink">{t("admin_audit.range_label")}</span>
            <div
              role="group"
              aria-label={t("admin_audit.range_label")}
              className="flex flex-wrap items-center gap-1"
            >
              {RANGE_OPTIONS.map((option) => (
                <Button
                  key={option}
                  variant={range === option ? "secondary" : "ghost"}
                  size="sm"
                  aria-pressed={range === option}
                  onClick={() => selectRange(option)}
                >
                  {t(`admin_audit.range_${option}`)}
                </Button>
              ))}
            </div>
          </div>
        </div>

        {range === "custom" ? (
          <div className="flex flex-wrap items-start gap-3">
            <div className="min-w-[200px] flex-1">
              <Field
                label={t("admin_audit.from_label")}
                htmlFor="audit-from"
                type="datetime-local"
                value={customFrom}
                onChange={(event) => {
                  setCustomFrom(event.target.value);
                  applyCustom(event.target.value, customTo);
                }}
              />
            </div>
            <div className="min-w-[200px] flex-1">
              <Field
                label={t("admin_audit.to_label")}
                htmlFor="audit-to"
                type="datetime-local"
                value={customTo}
                error={customError}
                onChange={(event) => {
                  setCustomTo(event.target.value);
                  applyCustom(customFrom, event.target.value);
                }}
              />
            </div>
          </div>
        ) : null}

        <div className="flex flex-wrap items-end gap-3">
          <div className="min-w-[220px] flex-1">
            <Field
              label={t("admin_audit.user_label")}
              htmlFor="audit-user"
              mono
              placeholder={t("admin_audit.user_placeholder")}
              value={userIdInput}
              error={userError}
              onChange={(event) => {
                setUserIdInput(event.target.value);
                setUserError(null);
              }}
              autoComplete="off"
            />
          </div>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" variant="secondary">
              {t("admin_audit.apply_filters")}
            </Button>
            <Button type="button" variant="ghost" onClick={handleClearFilters}>
              {t("admin_audit.clear_filters")}
            </Button>
            <Button type="button" variant="secondary" onClick={handleRefresh}>
              {t("admin_audit.refresh")}
            </Button>
          </div>
        </div>
      </form>

      {auditQuery.isPending ? (
        <p role="status" className="body text-ink-muted">
          {t("admin_audit.loading")}
        </p>
      ) : auditProblem !== null ? (
        <div className="flex flex-col gap-3">
          <ProblemAlert
            code={auditProblem.code}
            detail={auditProblem.detail}
            requestId={auditProblem.requestId}
          />
          <div>
            <Button variant="secondary" onClick={() => void auditQuery.refetch()}>
              {t("common.retry")}
            </Button>
          </div>
        </div>
      ) : events.length === 0 ? (
        <p className="caption text-ink-muted">{t("admin_audit.empty")}</p>
      ) : (
        <ol
          aria-label={t("admin_audit.timeline_label")}
          className="border-line bg-surface divide-line flex flex-col divide-y rounded-[var(--radius-md)] border"
        >
          {events.map((event) => {
            const meta = AUDIT_META[event.kind];
            const details = detailText(event.details);
            return (
              <li key={event.id} className="flex flex-col gap-1 p-4">
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                  <time dateTime={event.occurred_at} className="metric text-ink">
                    {formatDateTime(event.occurred_at)}
                  </time>
                  <span aria-hidden="true" className={meta.className}>
                    {meta.glyph}
                  </span>
                  <span className="label-mono text-ink">{event.kind}</span>
                </div>
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
                  <AuditId label={t("admin_audit.id_actor")} id={event.actor_id} />
                  <AuditId label={t("admin_audit.id_user")} id={event.subject_user_id} />
                  <AuditId label={t("admin_audit.id_team")} id={event.subject_team_id} />
                  <AuditId label={t("admin_audit.id_item")} id={event.subject_id} />
                  {details.length > 0 ? (
                    <span className="code text-ink-muted break-all">{details}</span>
                  ) : null}
                </div>
              </li>
            );
          })}
        </ol>
      )}

      {auditQuery.data !== undefined ? (
        <Pagination
          page={page}
          pageSize={PAGE_SIZE}
          total={auditQuery.data.total}
          onPageChange={setPage}
        />
      ) : null}
    </section>
  );
}
