import { Pin, PinOff } from "lucide-react";
import type { Ref } from "react";
import { useTranslation } from "react-i18next";
import { NavLink } from "react-router";
import type { components } from "@/api/schema";
import { useAuth } from "@/auth/auth-context";
import { AxonLockup, AxonMark } from "@/components/brand/axon-logo";
import { EnvChip, EnvMark } from "@/components/status/env-chip";
import { ADMIN_NAV, NAV_LINK_CLASS, PRIMARY_NAV, type NavItem } from "@/components/shell/nav-items";
import { UserMenu } from "@/components/shell/user-menu";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

type Me = components["schemas"]["Me"];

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

export interface SidebarContentProps {
  me: Me;
  pendingCount: number;
  onSignOut: () => void;
  /** Only where the sidebar can be pinned: the rail has no pin button. */
  pin?: { pinned: boolean; onToggle: () => void };
  pinRef?: Ref<HTMLButtonElement>;
}

/** What the docked sidebar, the rail and the overlay all show. */
export function SidebarContent({
  me,
  pendingCount,
  onSignOut,
  pin,
  pinRef,
}: SidebarContentProps): React.JSX.Element {
  const { t } = useTranslation();
  const { bootstrap } = useAuth();
  const isAdmin = me.user.role === "admin";

  const PinIcon = pin?.pinned ? PinOff : Pin;
  const pinLabel = t(pin?.pinned ? "shell.unpin_sidebar" : "shell.pin_sidebar");

  return (
    <>
      <div className="flex flex-col items-center gap-2 px-3 py-3 min-[960px]:items-start min-[960px]:px-4">
        <AxonMark className="h-9 w-9 shrink-0 min-[960px]:hidden" />
        <div className="hidden w-full items-center justify-between min-[960px]:flex">
          <AxonLockup />
          {pin ? (
            <Button
              ref={pinRef}
              variant="ghost"
              size="icon"
              aria-label={pinLabel}
              title={pinLabel}
              onClick={pin.onToggle}
            >
              <PinIcon size={16} strokeWidth={1.5} aria-hidden="true" />
            </Button>
          ) : null}
        </div>
        <EnvChip env={bootstrap.runtime.env} className="hidden min-[960px]:inline-flex" />
        <EnvMark env={bootstrap.runtime.env} className="min-[960px]:hidden" />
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

      <div className="border-line border-t p-1.5 min-[960px]:p-3">
        <UserMenu user={me.user} onSignOut={onSignOut} />
      </div>
    </>
  );
}
