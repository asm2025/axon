import { ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { useAuth } from "@/auth/auth-context";
import { UserStatusBadge } from "@/components/status/user-status-badge";
import { PageHeader } from "@/components/ui/page-header";

export function HomePage(): React.JSX.Element | null {
  const { bootstrap, state } = useAuth();
  const { t } = useTranslation();

  if (state.status !== "authenticated") {
    return null;
  }
  const me = state.me;
  const isOidc = bootstrap.auth.mode === "oidc";

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <PageHeader title={t("home.title")} description={t("home.body")} />

      <div className="border-line bg-surface rounded-[var(--radius-md)] border">
        <dl className="divide-line flex flex-col divide-y">
          <div className="flex flex-wrap items-start justify-between gap-2 px-4 py-3">
            <dt className="eyebrow text-ink-faint">{t("home.name")}</dt>
            <dd className="body text-ink max-w-full text-right wrap-anywhere">
              {me.user.display_name}
            </dd>
          </div>
          <div className="flex flex-wrap items-start justify-between gap-2 px-4 py-3">
            <dt className="eyebrow text-ink-faint">{t("home.email")}</dt>
            <dd className="body text-ink max-w-full text-right wrap-anywhere">
              {isOidc ? (me.user.email ?? "—") : t("home.local_key")}
            </dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
            <dt className="eyebrow text-ink-faint">{t("home.role")}</dt>
            <dd className="label-mono text-ink">{t(`shell.role_${me.user.role}`)}</dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
            <dt className="eyebrow text-ink-faint">{t("home.status")}</dt>
            <dd>
              <UserStatusBadge status={me.user.status} />
            </dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
            <dt className="eyebrow text-ink-faint">{t("home.auth_mode")}</dt>
            <dd className="label-mono text-ink">{bootstrap.auth.mode}</dd>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
            <dt className="eyebrow text-ink-faint">{t("home.teams")}</dt>
            <dd>
              <Link
                to="/teams"
                className="ax-touch metric text-ink hover:text-ink-muted focus-visible:outline-focus inline-flex items-center gap-1 rounded-[var(--radius-xs)] focus-visible:outline-2 focus-visible:outline-offset-2"
              >
                {me.teams.length}
                <ChevronRight size={16} strokeWidth={1.5} aria-hidden="true" />
              </Link>
            </dd>
          </div>
        </dl>
      </div>

      <div className="flex flex-col gap-2">
        <h2 className="eyebrow text-ink-muted">{t("home.next_steps")}</h2>
        <ul className="divide-line border-line flex flex-col divide-y border-y">
          <li>
            <Link
              to="/tokens"
              className="ax-touch text-ink hover:bg-raised focus-visible:outline-focus flex items-center justify-between gap-3 py-3 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              <span className="body-strong">{t("home.create_token")}</span>
              <ChevronRight
                size={16}
                strokeWidth={1.5}
                aria-hidden="true"
                className="text-ink-muted"
              />
            </Link>
          </li>
          <li>
            <Link
              to="/teams"
              className="ax-touch text-ink hover:bg-raised focus-visible:outline-focus flex items-center justify-between gap-3 py-3 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              <span className="body-strong">{t("home.create_team")}</span>
              <ChevronRight
                size={16}
                strokeWidth={1.5}
                aria-hidden="true"
                className="text-ink-muted"
              />
            </Link>
          </li>
        </ul>
      </div>
    </section>
  );
}
