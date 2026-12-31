import { http, HttpResponse } from "msw";
import type { components } from "@/api/schema";
import type { AppEnv, BootstrapConfig } from "@/config/runtime";

export const API_ORIGIN = "https://axongw.local:44410";
export const WEB_ORIGIN = "https://axongw.local:44415";

type AuthConfig = components["schemas"]["AuthConfig"];
type Me = components["schemas"]["Me"];
type Problem = components["schemas"]["Problem"];
type UserPage = components["schemas"]["UserPage"];

export function oidcAuthConfig(): AuthConfig {
  return {
    mode: "oidc",
    oidc: {
      issuer: "https://axongw.local:8080",
      web_client_id: "axon-web",
      audiences: ["axon"],
      scopes: ["openid", "profile", "email", "offline_access"],
    },
    web_url: WEB_ORIGIN,
  };
}

export function apiKeyAuthConfig(): AuthConfig {
  return {
    mode: "api_key",
    oidc: null,
    web_url: WEB_ORIGIN,
  };
}

export function oidcBootstrap(env: AppEnv = "development"): BootstrapConfig {
  return {
    runtime: { apiBaseUrl: API_ORIGIN, env },
    auth: oidcAuthConfig(),
  };
}

export function apiKeyBootstrap(env: AppEnv = "development"): BootstrapConfig {
  return {
    runtime: { apiBaseUrl: API_ORIGIN, env },
    auth: apiKeyAuthConfig(),
  };
}

export function activeMemberMe(): Me {
  return {
    user: {
      created_at: "2026-01-01T00:00:00Z",
      display_name: "Mia Member",
      email: "member@axongw.dev",
      email_verified: true,
      id: "u-member",
      role: "member",
      status: "active",
    },
    teams: [],
    account_url: "https://axongw.local:8080/ui/console/users/me",
  };
}

export function activeAdminMe(): Me {
  return {
    user: {
      created_at: "2026-01-01T00:00:00Z",
      display_name: "Ada Admin",
      email: "admin@axongw.dev",
      email_verified: true,
      id: "u-admin",
      role: "admin",
      status: "active",
    },
    teams: [],
    account_url: "https://axongw.local:8080/ui/console/users/me",
  };
}

export function pendingMe(): Me {
  return {
    user: {
      created_at: "2026-01-01T00:00:00Z",
      display_name: "Pat Pending",
      email: "pending@axongw.dev",
      email_verified: true,
      id: "u-pending",
      role: "member",
      status: "pending",
    },
    teams: [
      { team: { id: "t-core", name: "core", created_at: "2026-01-01T00:00:00Z" }, role: "member" },
      {
        team: { id: "t-infra", name: "infra", created_at: "2026-01-01T00:00:00Z" },
        role: "member",
      },
    ],
    account_url: null,
  };
}

export function problem(
  code: components["schemas"]["ErrorCode"],
  status: number,
  requestId: string | null,
): Problem {
  return {
    type: `urn:axon:problem:${code}`,
    title: code,
    status,
    code,
    request_id: requestId,
  };
}

export function accountDisabledProblem(requestId = "req-disabled"): Problem {
  return problem("account_disabled", 403, requestId);
}

export function unauthenticatedProblem(requestId = "req-unauth"): Problem {
  return problem("unauthenticated", 401, requestId);
}

export function userPage(total: number, items: components["schemas"]["User"][] = []): UserPage {
  return { items, page: 1, page_size: 1, total };
}

export function configJsonHandler(env: AppEnv = "development") {
  return http.get("*/config.json", () => HttpResponse.json({ API_BASE_URL: API_ORIGIN, ENV: env }));
}

export function authConfigHandler(config: AuthConfig) {
  return http.get(`${API_ORIGIN}/api/v1/auth/config`, () => HttpResponse.json(config));
}

export function meHandler(me: Me) {
  return http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(me));
}

export function pendingCountHandler(total: number) {
  return http.get(`${API_ORIGIN}/api/v1/admin/users`, () => HttpResponse.json(userPage(total)));
}

export function problemResponse(
  body: Problem,
  status: number = body.status,
): HttpResponse<Problem> {
  return HttpResponse.json(body, {
    status,
    headers: { "content-type": "application/problem+json" },
  });
}

type Token = components["schemas"]["Token"];
type Team = components["schemas"]["Team"];
type TeamDetail = components["schemas"]["TeamDetail"];
type TeamMembership = components["schemas"]["TeamMembership"];
type Invite = components["schemas"]["Invite"];
type User = components["schemas"]["User"];
type UserDetail = components["schemas"]["UserDetail"];
type OwnerlessTeam = components["schemas"]["OwnerlessTeam"];
type OwnerlessTeamPage = components["schemas"]["OwnerlessTeamPage"];
type AuditEvent = components["schemas"]["AuditEvent"];
type AuditPage = components["schemas"]["AuditPage"];

export function sampleToken(overrides: Partial<Token> = {}): Token {
  return {
    id: "01950000-0000-7000-8000-000000000101",
    name: "ci-runner",
    prefix: "axk_1a2b3c4d",
    team_id: null,
    team_name: null,
    created_at: "2026-12-01T10:00:00Z",
    expires_at: "2027-01-01T10:00:00Z",
    last_used_at: "2026-12-20T08:30:00Z",
    ...overrides,
  };
}

export function sampleTeam(overrides: Partial<Team> = {}): Team {
  return {
    id: "01950000-0000-7000-8000-000000000201",
    name: "Core platform",
    created_at: "2026-01-01T00:00:00Z",
    ...overrides,
  };
}

export function sampleTeamDetail(overrides: Partial<TeamDetail> = {}): TeamDetail {
  return {
    team: sampleTeam(),
    role: "owner",
    members: [],
    ...overrides,
  };
}

export function sampleTeamMembership(overrides: Partial<TeamMembership> = {}): TeamMembership {
  return {
    team: sampleTeam(),
    role: "member",
    invited_by: null,
    ...overrides,
  };
}

export function sampleInvite(overrides: Partial<Invite> = {}): Invite {
  return {
    id: "01950000-0000-7000-8000-000000000301",
    team_id: "01950000-0000-7000-8000-000000000201",
    email: null,
    created_by: "01950000-0000-7000-8000-000000000001",
    created_at: "2026-12-01T10:00:00Z",
    expires_at: "2026-12-08T10:00:00Z",
    ...overrides,
  };
}

export function sampleUser(overrides: Partial<User> = {}): User {
  return {
    id: "01950000-0000-7000-8000-000000000001",
    display_name: "Mia Member",
    email: "member@axongw.dev",
    email_verified: true,
    role: "member",
    status: "active",
    created_at: "2026-01-01T00:00:00Z",
    last_seen_at: "2026-12-20T08:30:00Z",
    ...overrides,
  };
}

export function sampleUserDetail(overrides: Partial<UserDetail> = {}): UserDetail {
  return {
    user: sampleUser(),
    teams: [],
    ...overrides,
  };
}

export function sampleOwnerlessTeam(overrides: Partial<OwnerlessTeam> = {}): OwnerlessTeam {
  return {
    team: sampleTeam({ id: "01950000-0000-7000-8000-000000000401", name: "Orphan team" }),
    can_delete: true,
    members: [],
    ...overrides,
  };
}

export function sampleAuditEvent(overrides: Partial<AuditEvent> = {}): AuditEvent {
  return {
    id: "01950000-0000-7000-8000-000000000501",
    kind: "user_approved",
    actor_id: "01950000-0000-7000-8000-000000000001",
    subject_user_id: "01950000-0000-7000-8000-000000000002",
    subject_team_id: null,
    subject_id: null,
    details: {},
    occurred_at: "2026-12-26T12:00:00Z",
    ...overrides,
  };
}

export function tokensHandler(tokens: Token[] = []) {
  return http.get(`${API_ORIGIN}/api/v1/tokens`, () => HttpResponse.json(tokens));
}

export function teamsHandler(teams: TeamMembership[] = []) {
  return http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(teams));
}

export function ownerlessTeamsHandler(total: number = 0, items: OwnerlessTeam[] = []) {
  const page: OwnerlessTeamPage = { items, page: 1, page_size: 20, total };
  return http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () => HttpResponse.json(page));
}

export function auditHandler(events: AuditEvent[] = [], total: number = events.length) {
  const page: AuditPage = { items: events, page: 1, page_size: 50, total };
  return http.get(`${API_ORIGIN}/api/v1/admin/audit`, () => HttpResponse.json(page));
}
