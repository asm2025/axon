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
      email: "member@axongw.local",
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
      email: "pending@axongw.local",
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
