import { LogOut, MoreHorizontal, X } from "lucide-react";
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
import {
  ADMIN_NAV,
  NAV_LINK_CLASS,
  PRIMARY_NAV,
  PROFILE_NAV,
  type NavItem,
} from "@/components/shell/nav-items";
import { cn } from "@/lib/utils";

type Me = components["schemas"]["Me"];

const ALL_NAV_PATHS: NavItem[] = [...PRIMARY_NAV, ...ADMIN_NAV, PROFILE_NAV];

function SheetNavLink({ item, badge }: { item: NavItem; badge?: number }): React.JSX.Element {
  const { t } = useTranslation();
  const label = t(item.labelKey);
  const Icon = item.icon;
  return (
    <SheetClose asChild>
      <NavLink
        to={item.to}
        end={item.end}
        aria-label={badge ? t("shell.users_pending", { label, total: badge }) : label}
        className={NAV_LINK_CLASS}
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
              size={20}
              strokeWidth={1.5}
              aria-hidden="true"
              className={isActive ? "text-accent" : undefined}
            />
            <span>{label}</span>
            {badge ? (
              <span className="label-mono text-ink ml-auto tabular-nums">{badge}</span>
            ) : null}
          </>
        )}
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
        <span className="text-ink body-strong truncate">{activeTitle}</span>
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
                  className="ax-touch text-ink-muted hover:bg-raised hover:text-ink inline-flex items-center justify-center rounded-[var(--radius-sm)] px-2 py-1"
                >
                  <X size={20} strokeWidth={1.5} aria-hidden="true" />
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
                  <p className="eyebrow text-ink-muted px-3">{t("shell.admin_navigation")}</p>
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
                <SheetNavLink item={PROFILE_NAV} />
              </div>
              <div className="border-line border-t pt-3">
                <ThemeSwitcher variant="labeled" />
              </div>
              <div className="border-line border-t pt-3">
                <button
                  type="button"
                  onClick={onSignOut}
                  aria-label={t("auth.sign_out")}
                  className="ax-touch text-ink-muted hover:bg-raised hover:text-ink body inline-flex items-center gap-3 rounded-[var(--radius-sm)] px-3 py-2"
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
