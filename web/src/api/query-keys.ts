import type { components } from "@/api/schema";

export interface AdminUsersParams {
  search: string;
  status: components["schemas"]["UserStatus"] | "";
  page: number;
  page_size: number;
}

export interface AdminAuditParams {
  kind: components["schemas"]["AuditKind"] | "";
  from: string;
  to: string;
  user: string;
  page: number;
  page_size: number;
}

export const queryKeys = {
  tokens: ["tokens"] as const,
  teams: ["teams", "list"] as const,
  teamDetail: (id: string) => ["teams", "detail", id] as const,
  teamInvites: (id: string) => ["teams", "invites", id] as const,
  adminUsersAll: ["admin", "users"] as const,
  adminPendingCount: ["admin", "users", "pending-count"] as const,
  adminUserLists: ["admin", "users", "list"] as const,
  adminUsers: (params: AdminUsersParams) => ["admin", "users", "list", params] as const,
  adminUserDetail: (id: string) => ["admin", "users", "detail", id] as const,
  // Apart from the detail: an inviter who is gone is cached here as null.
  adminInviter: (id: string) => ["admin", "users", "inviter", id] as const,
  adminOwnerlessTeamsAll: ["admin", "ownerless-teams"] as const,
  adminOwnerlessTeams: (page: number) => ["admin", "ownerless-teams", page] as const,
  adminAuditAll: ["admin", "audit"] as const,
  adminAudit: (params: AdminAuditParams) => ["admin", "audit", params] as const,
};
