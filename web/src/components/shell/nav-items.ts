import {
  Home,
  KeyRound,
  ScrollText,
  UserCog,
  UserRound,
  Users,
  type LucideIcon,
} from "lucide-react";

export interface NavItem {
  labelKey: string;
  to: string;
  icon: LucideIcon;
  end?: boolean;
}

export const PRIMARY_NAV: NavItem[] = [
  { labelKey: "shell.home", to: "/", icon: Home, end: true },
  { labelKey: "shell.tokens", to: "/tokens", icon: KeyRound },
  { labelKey: "shell.teams", to: "/teams", icon: Users },
];

export const PROFILE_NAV: NavItem = {
  labelKey: "shell.profile",
  to: "/profile",
  icon: UserRound,
};

// Radix `asChild` joins class names as text, so a link inside a Slot cannot take NavLink's
// className function. The active look hangs on `aria-current`, which NavLink sets itself.
export const NAV_LINK_CLASS =
  "ax-touch text-ink-muted hover:bg-raised hover:text-ink aria-[current=page]:bg-accent-soft aria-[current=page]:text-ink relative flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-2 text-[14px] leading-[22px] transition-colors duration-120 ease-out aria-[current=page]:font-medium";

export const ADMIN_NAV: NavItem[] = [
  { labelKey: "shell.users", to: "/admin/users", icon: UserCog },
  { labelKey: "shell.audit", to: "/admin/audit", icon: ScrollText },
];
