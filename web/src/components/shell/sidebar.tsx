import { LogOut } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NavLink } from "react-router";
import type { components } from "@/api/schema";
import { useAuth } from "@/auth/auth-context";
import { AxonLockup, AxonMark } from "@/components/brand/axon-logo";
import { EnvChip, EnvMark } from "@/components/status/env-chip";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";
import { ADMIN_NAV, NAV_LINK_CLASS, PRIMARY_NAV, type NavItem } from "@/components/shell/nav-items";
import { cn } from "@/lib/utils";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

type Me = components["schemas"]["Me"];

function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  return parts
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? "")
    .join("");
}

function SidebarLink({ item, badge }: { item: NavItem; badge?: number }): React.JSX.Element {
  const { t } = useTranslation();
  const label = t(item.labelKey);
  const name = badge ? t("shell.users_pending", { label, total: badge }) : label;
  const Icon = item.icon;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <NavLink
          to={item.to}
          end={item.end}
          aria-label={name}
          className={cn(NAV_LINK_CLASS, "justify-center min-[960px]:justify-start")}
        >
          {({ isActive }) => (
            <>
              {isActive ? (
                <span
                  aria-hidden="true"
                  className="bg-accent absolute inset-y-2 left-0 w-0.5 rounded-full"
                />
              ) : null}
              <Icon
                size={16}
                strokeWidth={1.5}
                aria-hidden="true"
                className={isActive ? "text-accent" : undefined}
              />
              <span className="hidden min-[960px]:inline">{label}</span>
              {badge !== undefined && badge > 0 ? (
                <span className="label-mono text-ink ml-auto hidden tabular-nums min-[960px]:inline">
                  {badge}
                </span>
              ) : null}
            </>
          )}
        </NavLink>
      </TooltipTrigger>
      <TooltipContent side="right" className="min-[960px]:hidden">
        {name}
      </TooltipContent>
    </Tooltip>
  );
}

export function Sidebar({
  me,
  pendingCount,
  onSignOut,
}: {
  me: Me;
  pendingCount: number;
  onSignOut: () => void;
}): React.JSX.Element {
  const { t } = useTranslation();
  const { bootstrap } = useAuth();
  const isAdmin = me.user.role === "admin";
  const authMode = bootstrap.auth.mode;

  // The whole sidebar scrolls, not the navigation alone: on a phone held sideways the logo and the
  // footer would leave the navigation room for a single link.
  return (
    <aside
      data-testid="sidebar"
      className="border-line bg-ground fixed inset-y-0 left-0 z-30 hidden w-[var(--rail-width)] [scrollbar-width:thin] flex-col overflow-x-hidden overflow-y-auto border-r min-[600px]:flex min-[960px]:w-[var(--sidebar-width)]"
    >
      <div className="flex flex-wrap items-center gap-2 px-3 py-3 min-[960px]:px-4">
        <AxonMark className="h-9 w-9 shrink-0 min-[960px]:hidden" />
        <div className="hidden min-[960px]:block">
          <AxonLockup />
        </div>
        <EnvChip env={bootstrap.runtime.env} className="ml-auto hidden min-[960px]:inline-flex" />
        <EnvMark env={bootstrap.runtime.env} className="w-full text-center min-[960px]:hidden" />
      </div>

      <nav
        aria-label={t("shell.primary_navigation")}
        className="flex flex-1 flex-col gap-1 px-2 py-2"
      >
        {PRIMARY_NAV.map((item) => (
          <SidebarLink key={item.to} item={item} />
        ))}
        {isAdmin ? (
          <div
            role="group"
            aria-label={t("shell.admin_navigation")}
            className="mt-4 flex flex-col gap-1"
          >
            <p className="eyebrow text-ink-muted hidden px-3 pb-1 min-[960px]:block">
              {t("shell.admin_navigation")}
            </p>
            {ADMIN_NAV.map((item) => (
              <SidebarLink
                key={item.to}
                item={item}
                badge={item.to === "/admin/users" ? pendingCount : undefined}
              />
            ))}
          </div>
        ) : null}
      </nav>

      <div className="border-line flex flex-col gap-2 border-t p-1.5 min-[960px]:p-3">
        <div className="flex justify-center min-[960px]:justify-start">
          <ThemeSwitcher variant="compact" className="flex-col min-[960px]:flex-row" />
        </div>
        <NavLink
          to="/profile"
          aria-label={me.user.display_name}
          className="ax-touch hover:bg-raised flex items-center justify-center gap-3 rounded-[var(--radius-sm)] px-2 py-1.5 min-[960px]:justify-start"
        >
          <span className="bg-raised border-line text-ink-muted caption flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-full border font-medium">
            {initials(me.user.display_name)}
          </span>
          <span className="hidden min-w-0 flex-col min-[960px]:flex">
            <span className="text-ink truncate text-[13px] leading-[18px] font-medium">
              {me.user.display_name}
            </span>
            <span className="label-mono text-ink-muted truncate">
              {t(`shell.role_${me.user.role}`)} · {authMode}
            </span>
          </span>
        </NavLink>
        <button
          type="button"
          onClick={onSignOut}
          aria-label={t("auth.sign_out")}
          className="ax-touch text-ink-muted hover:bg-raised hover:text-ink caption inline-flex items-center justify-center gap-2 rounded-[var(--radius-sm)] px-2 py-1.5"
        >
          <LogOut size={16} strokeWidth={1.5} aria-hidden="true" />
          <span className="hidden min-[960px]:inline">{t("auth.sign_out")}</span>
        </button>
      </div>
    </aside>
  );
}
