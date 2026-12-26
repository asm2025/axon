import { InMemoryWebStorage, UserManager, WebStorageStateStore } from "oidc-client-ts";
import { createSafeSessionStorage, sanitizeReturnTo } from "@/auth/storage";
import type { AuthConfig } from "@/config/runtime";

export interface OidcRedirectState {
  returnTo: string;
  silentAttempt?: boolean;
}

export interface OidcUserLike {
  access_token: string;
  refresh_token?: string | null;
  id_token?: string | null;
  expired?: boolean;
  state?: unknown;
}

export interface OidcUserManagerLike {
  getUser(): Promise<OidcUserLike | null>;
  signinRedirect(args?: { prompt?: string; state?: OidcRedirectState }): Promise<void>;
  signinRedirectCallback(url?: string): Promise<OidcUserLike>;
  signinSilent(): Promise<OidcUserLike | null>;
  revokeTokens(types?: ("access_token" | "refresh_token")[]): Promise<void>;
  removeUser(): Promise<void>;
  signoutRedirect(args?: { id_token_hint?: string }): Promise<void>;
}

export function createOidcUserManager(
  oidcConfig: NonNullable<AuthConfig["oidc"]>,
  origin: string = window.location.origin,
): UserManager {
  const base = origin.replace(/\/+$/, "");
  return new UserManager({
    authority: oidcConfig.issuer,
    client_id: oidcConfig.web_client_id ?? "",
    redirect_uri: `${base}/auth/callback`,
    post_logout_redirect_uri: base,
    response_type: "code",
    scope: oidcConfig.scopes.join(" "),
    userStore: new WebStorageStateStore({ store: new InMemoryWebStorage() }),
    stateStore: new WebStorageStateStore({ store: createSafeSessionStorage() }),
    automaticSilentRenew: false,
    monitorSession: false,
    revokeTokenTypes: ["refresh_token"],
    // The library waits forever by default, and sign-out waits for the revocation.
    requestTimeoutInSeconds: 10,
  });
}

const SILENT_LOGIN_ERRORS = new Set([
  "login_required",
  "interaction_required",
  "consent_required",
  "account_selection_required",
]);

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value === "object" && value !== null) {
    return value as Record<string, unknown>;
  }
  return null;
}

function errorCodeFromUrl(value: string): string | null {
  const match = /[?&]error=([^&#]+)/.exec(value);
  if (match?.[1] === undefined) {
    return null;
  }
  try {
    return decodeURIComponent(match[1]);
  } catch {
    return match[1];
  }
}

export function isSilentLoginError(error: unknown): boolean {
  const record = asRecord(error);
  if (record === null) {
    return false;
  }
  if (typeof record.error === "string" && SILENT_LOGIN_ERRORS.has(record.error)) {
    return true;
  }
  for (const key of ["url", "message"]) {
    const value = record[key];
    if (typeof value === "string") {
      const code = errorCodeFromUrl(value);
      if (code !== null && SILENT_LOGIN_ERRORS.has(code)) {
        return true;
      }
    }
  }
  return false;
}

export function isRefreshRefused(error: unknown): boolean {
  const record = asRecord(error);
  if (record === null || record.name !== "ErrorResponse") {
    return false;
  }
  if (typeof record.error !== "string") {
    return false;
  }
  return record.error !== "server_error" && record.error !== "temporarily_unavailable";
}

export function readRedirectState(value: unknown): OidcRedirectState {
  const record = asRecord(value);
  const rawReturnTo = typeof record?.returnTo === "string" ? record.returnTo : null;
  const returnTo = sanitizeReturnTo(rawReturnTo);
  if (record?.silentAttempt === true) {
    return { returnTo, silentAttempt: true };
  }
  return { returnTo };
}
