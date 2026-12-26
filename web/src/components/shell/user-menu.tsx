import { EllipsisVertical, LogOut } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Link, useLocation } from "react-router";
import type { components } from "@/api/schema";
import { useAuth } from "@/auth/auth-context";
import { PROFILE_NAV } from "@/components/shell/nav-items";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  return parts
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? "")
    .join("");
}

/** The signed-in user's card at the foot of the sidebar. The whole card opens the account menu. */
export function UserMenu({
  user,
  onSignOut,
}: {
  user: components["schemas"]["Me"]["user"];
  onSignOut: () => void;
}): React.JSX.Element {
  const { t } = useTranslation();
  const { bootstrap } = useAuth();
  const { pathname } = useLocation();
  const ProfileIcon = PROFILE_NAV.icon;

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={t("shell.account_menu", { name: user.display_name })}
          className="ax-touch border-line bg-surface hover:border-line-strong data-[state=open]:border-line-strong focus-visible:outline-focus flex w-full cursor-pointer items-center justify-center gap-3 rounded-[var(--radius-md)] border p-1.5 text-start transition-colors duration-120 ease-out focus-visible:outline-2 focus-visible:outline-offset-2 min-[960px]:justify-start min-[960px]:p-3"
        >
          <span
            aria-hidden="true"
            className="bg-accent text-on-accent font-display flex size-9 shrink-0 items-center justify-center rounded-[var(--radius-sm)] text-[13px] leading-none font-bold"
          >
            {initials(user.display_name)}
          </span>
          <span className="hidden min-w-0 flex-1 flex-col min-[960px]:flex">
            <span className="text-ink truncate text-[13px] leading-[18px] font-medium">
              {user.display_name}
            </span>
            <span className="label-mono text-ink-muted truncate">
              {t(`shell.role_${user.role}`)} · {bootstrap.auth.mode}
            </span>
          </span>
          <EllipsisVertical
            size={16}
            strokeWidth={1.5}
            aria-hidden="true"
            className="text-ink-muted hidden shrink-0 min-[960px]:block"
          />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top">
        <DropdownMenuItem asChild>
          <Link to={PROFILE_NAV.to} aria-current={pathname === PROFILE_NAV.to ? "page" : undefined}>
            <ProfileIcon size={16} strokeWidth={1.5} aria-hidden="true" />
            {t(PROFILE_NAV.labelKey)}
          </Link>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={onSignOut}>
          <LogOut size={16} strokeWidth={1.5} aria-hidden="true" />
          {t("auth.sign_out")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
