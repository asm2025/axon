import { LogOut } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NavLink } from "react-router";
import type { components } from "@/api/schema";
import { useAuth } from "@/auth/auth-context";
import { AxonLockup, AxonMark } from "@/components/brand/axon-logo";
import { EnvChip } from "@/components/status/env-chip";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";
import { ADMIN_NAV, PRIMARY_NAV, type NavItem } from "@/components/shell/nav-items";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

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
  const Icon = item.icon;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <NavLink
          to={item.to}
          end={item.end}
          aria-label={label}
          className={({ isActive }) =>
            cn(
              "ax-touch relative flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-2 text-[14px] leading-[22px] transition-colors duration-120 ease-out",
              isActive
                ? "bg-accent-soft text-ink font-medium"
                : "text-ink-muted hover:bg-raised hover:text-ink",
            )
          }
        >
          {({ isActive }) => (
            <>
              {isActive ? (
                <span aria-hidden="true" className="bg-accent absolute inset-y-1 left-0 w-0.5" />
              ) : null}
              <Icon
                size={16}
                strokeWidth={1.5}
                aria-hidden="true"
                className={isActive ? "text-accent" : undefined}
              />
              <span className="hidden min-[960px]:inline">{label}</span>
              {badge !== undefined && badge > 0 ? (
                <span className="label-mono text-ink ml-auto tabular-nums">{badge}</span>
              ) : null}
            </>
          )}
        </NavLink>
      </TooltipTrigger>
      <TooltipContent side="right" className="min-[960px]:hidden">
        {label}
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

  return (
    <aside
      data-testid="sidebar"
      className="border-line bg-ground fixed inset-y-0 left-0 z-30 hidden w-[var(--rail-width)] flex-col border-r min-[600px]:flex min-[960px]:w-[var(--sidebar-width)]"
    >
      <div className="flex items-center gap-2 px-3 py-3 min-[960px]:px-4">
        <AxonMark className="h-9 w-9 shrink-0 min-[960px]:hidden" />
        <div className="hidden min-[960px]:block">
          <AxonLockup />
        </div>
        <EnvChip env={bootstrap.runtime.env} className="ml-auto hidden min-[960px]:inline-flex" />
      </div>

      <nav
        aria-label={t("shell.primary_navigation")}
        className="flex flex-1 flex-col gap-1 overflow-y-auto px-2 py-2"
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
            <p className="eyebrow text-ink-faint hidden px-2 pb-1 min-[960px]:block">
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

      <div className="border-line flex flex-col gap-2 border-t p-2 min-[960px]:p-3">
        <div className="flex justify-center min-[960px]:justify-start">
          <ThemeSwitcher variant="compact" className="flex-col min-[960px]:flex-row" />
        </div>
        <NavLink
          to="/profile"
          aria-label={me.user.display_name}
          className="ax-touch hover:bg-raised flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-1.5"
        >
          <span className="bg-raised text-ink flex h-7 w-7 shrink-0 items-center justify-center rounded-full text-[12px] leading-[16px] font-medium">
            {initials(me.user.display_name)}
          </span>
          <span className="hidden min-w-0 flex-col min-[960px]:flex">
            <span className="text-ink truncate text-[14px] leading-[22px] font-medium">
              {me.user.display_name}
            </span>
            <span className="text-ink-muted truncate text-[12px] leading-[18px]">
              {t(`shell.role_${me.user.role}`)} · {authMode}
            </span>
          </span>
        </NavLink>
        <button
          type="button"
          onClick={onSignOut}
          aria-label={t("auth.sign_out")}
          className="ax-touch text-ink-muted hover:bg-raised hover:text-ink inline-flex items-center justify-center gap-2 rounded-[var(--radius-sm)] px-2 py-1.5 text-[12px] leading-[18px]"
        >
          <LogOut size={16} strokeWidth={1.5} aria-hidden="true" />
          <span className="hidden min-[960px]:inline">{t("auth.sign_out")}</span>
        </button>
      </div>
    </aside>
  );
}
