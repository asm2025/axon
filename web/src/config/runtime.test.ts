import { describe, expect, it, vi } from "vitest";
import { isApiProblemError, toApiProblemError } from "@/api/problem";
import { loadAuthConfig, loadRuntimeConfig } from "@/config/runtime";

function jsonResponse(body: unknown, init?: ResponseInit): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "content-type": "application/json" },
    ...init,
  });
}

function problemResponse(status: number, body: Record<string, unknown>): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/problem+json" },
  });
}

const OIDC_CONFIG = {
  mode: "oidc",
  oidc: {
    issuer: "https://axongw.local:8080",
    web_client_id: "axon-web",
    app_client_id: null,
    cli_client_id: null,
    audiences: ["axon"],
    scopes: ["openid", "profile", "email", "offline_access"],
  },
  web_url: "https://axongw.local:44415",
};

describe("loadRuntimeConfig", () => {
  it("loads_valid_config_json_and_strips_trailing_slashes", async () => {
    const fetchFn = vi.fn(async () =>
      jsonResponse({ API_BASE_URL: "https://axongw.local:44410//", ENV: "development" }),
    );
    const config = await loadRuntimeConfig(fetchFn as unknown as typeof fetch);
    expect(config).toEqual({
      apiBaseUrl: "https://axongw.local:44410",
      env: "development",
    });
    expect(fetchFn).toHaveBeenCalledWith(
      "/config.json",
      expect.objectContaining({ cache: "no-store" }),
    );
  });

  it("rejects_invalid_env_and_non_http_api_base_url", async () => {
    const badEnv = vi.fn(async () =>
      jsonResponse({ API_BASE_URL: "https://axongw.local:44410", ENV: "staging" }),
    );
    await expect(loadRuntimeConfig(badEnv as unknown as typeof fetch)).rejects.toThrow(/ENV/);

    const badScheme = vi.fn(async () =>
      jsonResponse({ API_BASE_URL: "ftp://axongw.local", ENV: "development" }),
    );
    await expect(loadRuntimeConfig(badScheme as unknown as typeof fetch)).rejects.toThrow(
      /http or https/,
    );

    const missing = vi.fn(async () => jsonResponse({ ENV: "development" }));
    await expect(loadRuntimeConfig(missing as unknown as typeof fetch)).rejects.toThrow(
      /API_BASE_URL/,
    );
  });
});

describe("loadAuthConfig", () => {
  it("loads_oidc_and_api_key_auth_config_and_rejects_incomplete_oidc", async () => {
    const oidcFetch = vi.fn(async () => jsonResponse(OIDC_CONFIG));
    const oidc = await loadAuthConfig(
      "https://axongw.local:44410",
      oidcFetch as unknown as typeof fetch,
    );
    expect(oidc.mode).toBe("oidc");
    expect(oidc.oidc?.web_client_id).toBe("axon-web");
    expect(oidcFetch).toHaveBeenCalledWith(
      "https://axongw.local:44410/api/v1/auth/config",
      expect.objectContaining({ cache: "no-store" }),
    );

    const apiKeyFetch = vi.fn(async () => jsonResponse({ mode: "api_key", oidc: null }));
    const apiKey = await loadAuthConfig(
      "https://axongw.local:44410",
      apiKeyFetch as unknown as typeof fetch,
    );
    expect(apiKey.mode).toBe("api_key");

    const withoutClient = vi.fn(async () =>
      jsonResponse({
        ...OIDC_CONFIG,
        oidc: { ...OIDC_CONFIG.oidc, web_client_id: "" },
      }),
    );
    await expect(
      loadAuthConfig("https://axongw.local:44410", withoutClient as unknown as typeof fetch),
    ).rejects.toThrow(/web_client_id/);

    const withoutIssuer = vi.fn(async () =>
      jsonResponse({
        ...OIDC_CONFIG,
        oidc: { ...OIDC_CONFIG.oidc, issuer: "" },
      }),
    );
    await expect(
      loadAuthConfig("https://axongw.local:44410", withoutIssuer as unknown as typeof fetch),
    ).rejects.toThrow(/issuer/);

    const unavailable = vi.fn(async () =>
      problemResponse(503, {
        type: "urn:axon:problem:service_unavailable",
        title: "Service unavailable",
        status: 503,
        code: "service_unavailable",
        request_id: "req-9",
      }),
    );
    try {
      await loadAuthConfig("https://axongw.local:44410", unavailable as unknown as typeof fetch);
      expect.unreachable("loadAuthConfig should have rejected");
    } catch (error) {
      expect(isApiProblemError(error)).toBe(true);
      if (isApiProblemError(error)) {
        expect(error).toBeInstanceOf(Error);
        expect(error.code).toBe("service_unavailable");
        expect(error.requestId).toBe("req-9");
      }
    }
  });
});

describe("toApiProblemError", () => {
  it("is exported for runtime error handling", () => {
    expect(typeof toApiProblemError).toBe("function");
  });
});
