import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Search } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";
import type { ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { asProblem, unwrap } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { OwnerlessTeamsSection } from "@/components/admin/ownerless-teams-section";
import { UserDetailDialog } from "@/components/admin/user-detail-dialog";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { UserStatusBadge } from "@/components/status/user-status-badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Pagination } from "@/components/ui/pagination";
import { formatDateTime } from "@/lib/format";

type User = components["schemas"]["User"];
type UserStatus = components["schemas"]["UserStatus"];

const PAGE_SIZE = 20;
const STATUS_FILTERS: { value: "" | UserStatus; labelKey: string }[] = [
  { value: "", labelKey: "admin_users.filter_all" },
  { value: "pending", labelKey: "admin_users.filter_pending" },
  { value: "active", labelKey: "admin_users.filter_active" },
  { value: "disabled", labelKey: "admin_users.filter_disabled" },
];

export function AdminUsersPage(): React.JSX.Element {
  const { state, apiClient, refreshMe } = useAuth();
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [searchParams, setSearchParams] = useSearchParams();

  const search = searchParams.get("search") ?? "";
  const rawStatus = searchParams.get("status");
  const status: "" | UserStatus =
    rawStatus === "pending" || rawStatus === "active" || rawStatus === "disabled" ? rawStatus : "";
  const rawPage = Number(searchParams.get("page") ?? "1");
  const page = Number.isFinite(rawPage) && rawPage >= 1 ? Math.floor(rawPage) : 1;
  const selfId = state.status === "authenticated" ? state.me.user.id : "";

  // What the user typed and the URL does not hold yet, and what the debounce last wrote there.
  const [searchDraft, setSearchDraft] = useState<string | null>(null);
  const [writtenSearch, setWrittenSearch] = useState<string | null>(null);
  const [seenSearch, setSeenSearch] = useState(search);
  if (search !== seenSearch) {
    setSeenSearch(search);
    setWrittenSearch(null);
    // Typing may have gone on past our own write, but any other change of the URL replaces the draft.
    if (search !== writtenSearch || search === searchDraft) {
      setSearchDraft(null);
    }
  }
  const [detailUserId, setDetailUserId] = useState<string | null>(null);
  const [approvingId, setApprovingId] = useState<string | null>(null);
  const [approveProblem, setApproveProblem] = useState<ApiProblemError | null>(null);

  const updateParams = useCallback(
    (changes: Record<string, string>, replace: boolean): void => {
      const next = new URLSearchParams(searchParams);
      for (const [key, value] of Object.entries(changes)) {
        if (value.length === 0) {
          next.delete(key);
        } else {
          next.set(key, value);
        }
      }
      setSearchParams(next, { replace });
    },
    [searchParams, setSearchParams],
  );

  useEffect(() => {
    if (searchDraft === null || searchDraft === search) {
      return;
    }
    const id = window.setTimeout(() => {
      setWrittenSearch(searchDraft);
      updateParams({ search: searchDraft, page: "1" }, true);
    }, 200);
    return () => window.clearTimeout(id);
  }, [searchDraft, search, updateParams]);

  const listParams = { search, status, page, page_size: PAGE_SIZE };
  const usersQuery = useQuery({
    queryKey: queryKeys.adminUsers(listParams),
    queryFn: async () =>
      unwrap(
        await apiClient.GET("/api/v1/admin/users", {
          params: {
            query: {
              ...(search.length > 0 ? { search } : {}),
              ...(status !== "" ? { status } : {}),
              page,
              page_size: PAGE_SIZE,
            },
          },
        }),
      ),
  });

  async function handleQuickApprove(target: User): Promise<void> {
    setApprovingId(target.id);
    setApproveProblem(null);
    try {
      unwrap(
        await apiClient.PATCH("/api/v1/admin/users/{id}", {
          params: { path: { id: target.id } },
          body: { status: "active" },
        }),
      );
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.adminUsersAll }),
        queryClient.invalidateQueries({ queryKey: queryKeys.adminOwnerlessTeamsAll }),
      ]);
      if (target.id === selfId) {
        await refreshMe();
      }
    } catch (caught) {
      setApproveProblem(asProblem(caught));
    } finally {
      setApprovingId(null);
    }
  }

  const users = usersQuery.data?.items ?? [];
  const usersProblem = usersQuery.isError ? asProblem(usersQuery.error) : null;

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <PageHeader title={t("admin_users.title")} description={t("admin_users.description")} />

      <OwnerlessTeamsSection />

      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="min-w-[200px] flex-1">
            <Input
              aria-label={t("admin_users.search_label")}
              placeholder={t("admin_users.search_placeholder")}
              leadingIcon={<Search size={16} strokeWidth={1.5} aria-hidden="true" />}
              value={searchDraft ?? search}
              onChange={(event) => setSearchDraft(event.target.value)}
              autoComplete="off"
            />
          </div>
          <div
            role="group"
            aria-label={t("admin_users.status_filter")}
            className="flex flex-wrap items-center gap-1"
          >
            {STATUS_FILTERS.map((filter) => (
              <Button
                key={filter.value || "all"}
                variant={status === filter.value ? "secondary" : "ghost"}
                size="sm"
                aria-pressed={status === filter.value}
                onClick={() => updateParams({ status: filter.value, page: "1" }, true)}
              >
                {t(filter.labelKey)}
              </Button>
            ))}
          </div>
        </div>

        {approveProblem !== null ? (
          <ProblemAlert
            code={approveProblem.code}
            detail={approveProblem.detail}
            requestId={approveProblem.requestId}
          />
        ) : null}

        {usersQuery.isPending ? (
          <p role="status" className="body text-ink-muted">
            {t("admin_users.loading")}
          </p>
        ) : usersProblem !== null ? (
          <div className="flex flex-col gap-3">
            <ProblemAlert
              code={usersProblem.code}
              detail={usersProblem.detail}
              requestId={usersProblem.requestId}
            />
            <div>
              <Button variant="secondary" onClick={() => void usersQuery.refetch()}>
                {t("common.retry")}
              </Button>
            </div>
          </div>
        ) : users.length === 0 ? (
          <p className="caption text-ink-muted">{t("admin_users.empty")}</p>
        ) : (
          <div
            data-scroll-region=""
            className="border-line bg-surface w-full max-w-full min-w-0 overflow-x-auto rounded-[var(--radius-md)] border"
          >
            <table className="w-full min-w-[640px] border-collapse text-left">
              <thead>
                <tr className="border-line border-b">
                  <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                    {t("admin_users.columns_user")}
                  </th>
                  <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                    {t("admin_users.columns_role")}
                  </th>
                  <th scope="col" className="eyebrow text-ink-faint px-4 py-2 font-normal">
                    {t("admin_users.columns_status")}
                  </th>
                  <th
                    scope="col"
                    className="eyebrow text-ink-faint px-4 py-2 text-right font-normal"
                  >
                    {t("admin_users.columns_last_seen")}
                  </th>
                  <th
                    scope="col"
                    aria-label={t("admin_users.columns_actions")}
                    className="px-4 py-2"
                  />
                </tr>
              </thead>
              <tbody className="divide-line divide-y">
                {users.map((entry) => (
                  <tr key={entry.id}>
                    <td className="px-4 py-3">
                      <div className="flex flex-col gap-0.5">
                        <span className="body-strong text-ink wrap-anywhere">
                          {entry.display_name}
                        </span>
                        <span className="caption text-ink-muted wrap-anywhere">
                          {entry.email ?? "—"}
                        </span>
                      </div>
                    </td>
                    <td className="px-4 py-3">
                      <span className="label-mono text-ink-muted">
                        {t(`shell.role_${entry.role}`)}
                      </span>
                    </td>
                    <td className="px-4 py-3">
                      <UserStatusBadge status={entry.status} />
                    </td>
                    <td className="px-4 py-3 text-right">
                      {entry.last_seen_at !== null && entry.last_seen_at !== undefined ? (
                        <time dateTime={entry.last_seen_at} className="metric text-ink">
                          {formatDateTime(entry.last_seen_at)}
                        </time>
                      ) : (
                        <span className="metric text-ink">{t("common.never")}</span>
                      )}
                    </td>
                    <td className="px-4 py-3">
                      <div className="flex flex-wrap items-center justify-end gap-2">
                        {entry.status === "pending" ? (
                          <Button
                            variant="secondary"
                            size="sm"
                            disabled={approvingId === entry.id}
                            onClick={() => void handleQuickApprove(entry)}
                          >
                            {approvingId === entry.id
                              ? t("admin_users.approving")
                              : t("admin_users.approve")}
                          </Button>
                        ) : null}
                        <Button variant="ghost" size="sm" onClick={() => setDetailUserId(entry.id)}>
                          {t("admin_users.details")}
                        </Button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {usersQuery.data !== undefined ? (
          <Pagination
            page={page}
            pageSize={PAGE_SIZE}
            total={usersQuery.data.total}
            onPageChange={(nextPage) => updateParams({ page: String(nextPage) }, true)}
          />
        ) : null}
      </div>

      <UserDetailDialog
        userId={detailUserId}
        onOpenChange={(open) => {
          if (!open) {
            setDetailUserId(null);
          }
        }}
      />
    </section>
  );
}
