import { Home, KeyRound, ScrollText, UserCog, Users, type LucideIcon } from "lucide-react";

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

export const ADMIN_NAV: NavItem[] = [
  { labelKey: "shell.users", to: "/admin/users", icon: UserCog },
  { labelKey: "shell.audit", to: "/admin/audit", icon: ScrollText },
];
