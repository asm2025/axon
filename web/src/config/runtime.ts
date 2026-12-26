import type { components } from "@/api/schema";
import { toApiProblemError, toNetworkProblemError } from "@/api/problem";

export type AppEnv = "development" | "qa" | "production";

export interface RuntimeConfig {
  apiBaseUrl: string;
  env: AppEnv;
}

export type AuthConfig = components["schemas"]["AuthConfig"];

export interface BootstrapConfig {
  runtime: RuntimeConfig;
  auth: AuthConfig;
}

const APP_ENVS: readonly AppEnv[] = ["development", "qa", "production"];

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return value as Record<string, unknown>;
  }
  return null;
}

async function readJson(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    return null;
  }
}

function parseRuntimeConfig(body: unknown): RuntimeConfig {
  const record = asRecord(body);
  if (record === null) {
    throw new Error("config.json must be a JSON object.");
  }
  const rawBaseUrl = record.API_BASE_URL;
  if (typeof rawBaseUrl !== "string" || rawBaseUrl.length === 0) {
    throw new Error("config.json API_BASE_URL is missing.");
  }
  let parsed: URL;
  try {
    parsed = new URL(rawBaseUrl);
  } catch {
    throw new Error("config.json API_BASE_URL must be an http or https URL.");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error("config.json API_BASE_URL must be an http or https URL.");
  }
  const rawEnv = record.ENV;
  if (typeof rawEnv !== "string" || !APP_ENVS.includes(rawEnv as AppEnv)) {
    throw new Error(
      `config.json ENV must be one of ${APP_ENVS.join(", ")}; got ${String(rawEnv)}.`,
    );
  }
  return {
    apiBaseUrl: rawBaseUrl.replace(/\/+$/, ""),
    env: rawEnv as AppEnv,
  };
}

function parseAuthConfig(body: unknown): AuthConfig {
  const record = asRecord(body);
  if (record === null) {
    throw new Error("The server returned an invalid auth config.");
  }
  const mode = record.mode;
  if (mode !== "oidc" && mode !== "api_key") {
    throw new Error(`The server returned an unknown auth mode: ${String(mode)}.`);
  }
  if (mode === "oidc") {
    const oidc = asRecord(record.oidc);
    if (oidc === null) {
      throw new Error("The server's OIDC auth config is missing oidc settings.");
    }
    if (typeof oidc.issuer !== "string" || oidc.issuer.length === 0) {
      throw new Error("The server's OIDC auth config is missing oidc.issuer.");
    }
    if (typeof oidc.web_client_id !== "string" || oidc.web_client_id.length === 0) {
      throw new Error("The server's OIDC auth config is missing oidc.web_client_id.");
    }
  }
  return record as unknown as AuthConfig;
}

export async function loadRuntimeConfig(fetchFn: typeof fetch = fetch): Promise<RuntimeConfig> {
  let response: Response;
  try {
    response = await fetchFn("/config.json", { cache: "no-store" });
  } catch {
    throw toNetworkProblemError();
  }
  const body = await readJson(response);
  if (!response.ok) {
    throw toApiProblemError(body, response);
  }
  return parseRuntimeConfig(body);
}

export async function loadAuthConfig(
  apiBaseUrl: string,
  fetchFn: typeof fetch = fetch,
): Promise<AuthConfig> {
  let response: Response;
  try {
    response = await fetchFn(`${apiBaseUrl}/api/v1/auth/config`, { cache: "no-store" });
  } catch {
    throw toNetworkProblemError();
  }
  const body = await readJson(response);
  if (!response.ok) {
    throw toApiProblemError(body, response);
  }
  return parseAuthConfig(body);
}

export async function loadBootstrapConfig(fetchFn: typeof fetch = fetch): Promise<BootstrapConfig> {
  const runtime = await loadRuntimeConfig(fetchFn);
  const auth = await loadAuthConfig(runtime.apiBaseUrl, fetchFn);
  return { runtime, auth };
}
