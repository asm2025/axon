import { LogOut, MoreHorizontal, UserRound, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NavLink, useLocation } from "react-router";
import type { components } from "@/api/schema";
import { useAuth } from "@/auth/auth-context";
import { AxonMark } from "@/components/brand/axon-logo";
import { EnvChip } from "@/components/status/env-chip";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@/components/ui/sheet";
import { ADMIN_NAV, PRIMARY_NAV, type NavItem } from "@/components/shell/nav-items";
import { cn } from "@/lib/utils";

type Me = components["schemas"]["Me"];

const ALL_NAV_PATHS: { labelKey: string; to: string }[] = [
  ...PRIMARY_NAV.map((item) => ({ labelKey: item.labelKey, to: item.to })),
  ...ADMIN_NAV.map((item) => ({ labelKey: item.labelKey, to: item.to })),
  { labelKey: "shell.profile", to: "/profile" },
];

function SheetNavLink({ item, badge }: { item: NavItem; badge?: number }): React.JSX.Element {
  const { t } = useTranslation();
  const label = t(item.labelKey);
  const Icon = item.icon;
  return (
    <SheetClose asChild>
      <NavLink
        to={item.to}
        end={item.end}
        aria-label={label}
        className={({ isActive }) =>
          cn(
            "ax-touch flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-2 text-[14px] leading-[22px]",
            isActive ? "bg-accent-soft text-ink font-medium" : "text-ink-muted hover:bg-raised",
          )
        }
      >
        <Icon size={20} strokeWidth={1.5} aria-hidden="true" />
        <span>{label}</span>
        {badge !== undefined && badge > 0 ? (
          <span className="label-mono text-ink ml-auto tabular-nums">{badge}</span>
        ) : null}
      </NavLink>
    </SheetClose>
  );
}

export function MobileNav({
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
  const location = useLocation();
  const isAdmin = me.user.role === "admin";

  const current =
    ALL_NAV_PATHS.find((item) => item.to !== "/" && location.pathname.startsWith(item.to)) ??
    ALL_NAV_PATHS[0];
  const activeTitle = current ? t(current.labelKey) : t("shell.home");

  return (
    <div data-testid="mobile-nav" className="min-[600px]:hidden">
      <header className="border-line bg-ground fixed inset-x-0 top-0 z-30 flex h-14 items-center gap-3 border-b px-3">
        <AxonMark className="h-6 w-6 shrink-0" />
        <span className="text-ink truncate text-[14px] leading-[22px] font-medium">
          {activeTitle}
        </span>
        <EnvChip env={bootstrap.runtime.env} className="ml-auto" />
      </header>

      <nav
        aria-label={t("shell.mobile_navigation")}
        className="border-line bg-ground fixed inset-x-0 bottom-0 z-30 grid grid-cols-4 border-t"
      >
        {PRIMARY_NAV.map((item) => {
          const Icon = item.icon;
          const label = t(item.labelKey);
          return (
            <NavLink
              key={item.to}
              to={item.to}
              end={item.end}
              aria-label={label}
              className="ax-touch flex flex-col items-center justify-center gap-1 py-2"
            >
              {({ isActive }) => (
                <>
                  <Icon
                    size={20}
                    strokeWidth={1.5}
                    aria-hidden="true"
                    className={isActive ? "text-accent" : "text-ink-muted"}
                  />
                  <span
                    className={cn(
                      "text-[11px] leading-[16px]",
                      isActive ? "text-ink" : "text-ink-muted",
                    )}
                  >
                    {label}
                  </span>
                </>
              )}
            </NavLink>
          );
        })}
        <Sheet>
          <SheetTrigger asChild>
            <button
              type="button"
              aria-label={t("shell.more")}
              className="ax-touch text-ink-muted flex flex-col items-center justify-center gap-1 py-2"
            >
              <MoreHorizontal size={20} strokeWidth={1.5} aria-hidden="true" />
              <span className="text-[11px] leading-[16px]">{t("shell.more")}</span>
            </button>
          </SheetTrigger>
          <SheetContent>
            <SheetHeader>
              <SheetTitle>{t("shell.more")}</SheetTitle>
              <SheetClose asChild>
                <button
                  type="button"
                  aria-label={t("shell.close_menu")}
                  className="ax-touch text-ink-muted hover:bg-raised hover:text-ink rounded-[var(--radius-sm)] px-2 py-1 text-[12px] leading-[18px]"
                >
                  <X size={16} strokeWidth={1.5} aria-hidden="true" />
                </button>
              </SheetClose>
            </SheetHeader>
            <div className="flex flex-col gap-4">
              {isAdmin ? (
                <div
                  role="group"
                  aria-label={t("shell.admin_navigation")}
                  className="flex flex-col gap-1"
                >
                  <p className="eyebrow text-ink-faint px-2">{t("shell.admin_navigation")}</p>
                  {ADMIN_NAV.map((item) => (
                    <SheetNavLink
                      key={item.to}
                      item={item}
                      badge={item.to === "/admin/users" ? pendingCount : undefined}
                    />
                  ))}
                </div>
              ) : null}
              <div className="border-line flex flex-col gap-1 border-t pt-3">
                <SheetClose asChild>
                  <NavLink
                    to="/profile"
                    aria-label={t("shell.profile")}
                    className="ax-touch text-ink-muted hover:bg-raised flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-2 text-[14px] leading-[22px]"
                  >
                    <UserRound size={20} strokeWidth={1.5} aria-hidden="true" />
                    <span>{t("shell.profile")}</span>
                  </NavLink>
                </SheetClose>
              </div>
              <div className="border-line border-t pt-3">
                <ThemeSwitcher variant="labeled" />
              </div>
              <div className="border-line border-t pt-3">
                <button
                  type="button"
                  onClick={onSignOut}
                  aria-label={t("auth.sign_out")}
                  className="ax-touch text-ink-muted hover:bg-raised hover:text-ink inline-flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-2 text-[14px] leading-[22px]"
                >
                  <LogOut size={20} strokeWidth={1.5} aria-hidden="true" />
                  <span>{t("auth.sign_out")}</span>
                </button>
              </div>
            </div>
          </SheetContent>
        </Sheet>
      </nav>
    </div>
  );
}
