import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import { StrictMode, useEffect, useRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiProblemError, isApiProblemError } from "@/api/problem";
import { AuthProvider } from "@/auth/auth-provider";
import { useAuth, type AuthContextValue } from "@/auth/auth-context";
import { createOidcUserManager, type OidcUserLike, type OidcUserManagerLike } from "@/auth/oidc";
import {
  OIDC_SILENT_ATTEMPT_KEY,
  OIDC_SIGNED_OUT_KEY,
  createSafeSessionStorage,
  safeSessionGet,
  safeSessionRemove,
  safeSessionSet,
  sanitizeReturnTo,
} from "@/auth/storage";
import type { BootstrapConfig } from "@/config/runtime";
import { InMemoryWebStorage, WebStorageStateStore } from "oidc-client-ts";

const OIDC_CONFIG = {
  issuer: "https://axongw.local:8080",
  web_client_id: "axon-web",
  audiences: ["axon"],
  scopes: ["openid", "profile", "email", "offline_access"],
};

const OIDC_BOOTSTRAP: BootstrapConfig = {
  runtime: { apiBaseUrl: "https://axongw.local:44410", env: "development" },
  auth: {
    mode: "oidc",
    oidc: OIDC_CONFIG,
    web_url: "https://axongw.local:44415",
  },
};

const ACTIVE_ME = {
  user: {
    created_at: "2026-01-01T00:00:00Z",
    display_name: "Ada Admin",
    email: "admin@axongw.dev",
    email_verified: true,
    id: "u1",
    role: "admin",
    status: "active",
  },
  teams: [],
  account_url: null,
};

function user(overrides: Partial<OidcUserLike> = {}): OidcUserLike {
  return {
    access_token: "token-1",
    refresh_token: "refresh-1",
    id_token: "id-1",
    expired: false,
    ...overrides,
  };
}

function makeManager(
  options: {
    getUser?: OidcUserManagerLike["getUser"];
    signinRedirect?: OidcUserManagerLike["signinRedirect"];
    signinRedirectCallback?: OidcUserManagerLike["signinRedirectCallback"];
    signinSilent?: OidcUserManagerLike["signinSilent"];
    revokeTokens?: OidcUserManagerLike["revokeTokens"];
    removeUser?: OidcUserManagerLike["removeUser"];
    signoutRedirect?: OidcUserManagerLike["signoutRedirect"];
  } = {},
) {
  return {
    getUser: vi.fn<OidcUserManagerLike["getUser"]>(options.getUser ?? (async () => null)),
    signinRedirect: vi.fn<OidcUserManagerLike["signinRedirect"]>(
      options.signinRedirect ?? (async () => undefined),
    ),
    signinRedirectCallback: vi.fn<OidcUserManagerLike["signinRedirectCallback"]>(
      options.signinRedirectCallback ??
        (async () => {
          throw new Error("signinRedirectCallback was not configured");
        }),
    ),
    signinSilent: vi.fn<OidcUserManagerLike["signinSilent"]>(
      options.signinSilent ?? (async () => null),
    ),
    revokeTokens: vi.fn<OidcUserManagerLike["revokeTokens"]>(
      options.revokeTokens ?? (async () => undefined),
    ),
    removeUser: vi.fn<OidcUserManagerLike["removeUser"]>(
      options.removeUser ?? (async () => undefined),
    ),
    signoutRedirect: vi.fn<OidcUserManagerLike["signoutRedirect"]>(
      options.signoutRedirect ?? (async () => undefined),
    ),
  };
}

function asRequest(input: RequestInfo | URL, init?: RequestInit): Request {
  return input instanceof Request ? input : new Request(input, init);
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function problemResponse(status: number, code: string, requestId = "req-1"): Response {
  return new Response(
    JSON.stringify({
      type: `urn:axon:problem:${code}`,
      title: code,
      status,
      code,
      request_id: requestId,
    }),
    { status, headers: { "content-type": "application/problem+json" } },
  );
}

interface RenderAuthOptions {
  bootstrap?: BootstrapConfig;
  manager?: OidcUserManagerLike;
  fetchFn: typeof fetch;
  initialPath?: string;
  strict?: boolean;
}

function renderAuth({
  bootstrap = OIDC_BOOTSTRAP,
  manager,
  fetchFn,
  initialPath = "/",
  strict = false,
}: RenderAuthOptions) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const captured: { current: AuthContextValue | null } = { current: null };
  function Capture() {
    const value = useAuth();
    captured.current = value;
    return <div data-testid="auth-status">{value.state.status}</div>;
  }
  const tree = (
    <QueryClientProvider client={queryClient}>
      <AuthProvider
        bootstrap={bootstrap}
        userManagerFactory={manager ? () => manager : undefined}
        fetch={fetchFn}
        initialPath={initialPath}
      >
        <Capture />
      </AuthProvider>
    </QueryClientProvider>
  );
  const rendered = render(strict ? <StrictMode>{tree}</StrictMode> : tree);
  return {
    queryClient,
    rendered,
    getAuth(): AuthContextValue {
      const value = captured.current;
      if (value === null) {
        throw new Error("Auth context was not captured.");
      }
      return value;
    },
  };
}

function errorResponseLike(error: string, state: unknown): Error {
  return Object.assign(new Error(error), { name: "ErrorResponse", error, state });
}

describe("auth storage helpers", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("storage_helpers_survive_throwing_session_storage", () => {
    const original = Object.getOwnPropertyDescriptor(window, "sessionStorage");
    Object.defineProperty(window, "sessionStorage", {
      configurable: true,
      get() {
        throw new DOMException("denied", "SecurityError");
      },
    });
    try {
      expect(() => safeSessionSet("k", "v")).not.toThrow();
      expect(safeSessionGet("k")).toBeNull();
      expect(() => safeSessionRemove("k")).not.toThrow();

      const storage = createSafeSessionStorage();
      expect(() => storage.setItem("a", "b")).not.toThrow();
      expect(storage.getItem("a")).toBe("b");
      expect(storage.length).toBe(1);
      expect(storage.key(0)).toBe("a");
      storage.removeItem("a");
      expect(storage.getItem("a")).toBeNull();
      storage.clear();
    } finally {
      if (original) {
        Object.defineProperty(window, "sessionStorage", original);
      } else {
        delete (window as unknown as Record<string, unknown>).sessionStorage;
      }
    }
  });

  it("sanitize_return_to_allows_relative_paths_with_hash_and_rejects_external_urls", () => {
    expect(sanitizeReturnTo("/invite#axi_123")).toBe("/invite#axi_123");
    expect(sanitizeReturnTo("/tokens?page=2")).toBe("/tokens?page=2");
    expect(sanitizeReturnTo("/")).toBe("/");
    expect(sanitizeReturnTo("https://evil.test")).toBe("/");
    expect(sanitizeReturnTo("//evil.test/x")).toBe("/");
    expect(sanitizeReturnTo("javascript:alert(1)")).toBe("/");
    expect(sanitizeReturnTo("/auth/callback")).toBe("/");
    expect(sanitizeReturnTo("/sign-in")).toBe("/");
  });

  it("creates_user_manager_with_in_memory_tokens_session_state_and_no_iframes", async () => {
    window.sessionStorage.clear();
    const manager = createOidcUserManager(OIDC_CONFIG, "https://axongw.local:44415");
    const settings = manager.settings;
    const userStore = settings.userStore as unknown as { _store?: unknown };
    const stateStore = settings.stateStore as unknown as { _store?: unknown };

    expect(settings.userStore).toBeInstanceOf(WebStorageStateStore);
    expect(userStore._store).toBeInstanceOf(InMemoryWebStorage);
    expect(settings.stateStore).toBeInstanceOf(WebStorageStateStore);
    expect(stateStore._store).not.toBeInstanceOf(InMemoryWebStorage);
    expect(settings.automaticSilentRenew).toBe(false);
    expect(settings.monitorSession).toBe(false);
    expect(settings.requestTimeoutInSeconds).toBe(10);
    expect(settings.redirect_uri).toBe("https://axongw.local:44415/auth/callback");
    expect(settings.post_logout_redirect_uri).toBe("https://axongw.local:44415");
    expect(settings.response_type).toBe("code");
    expect(settings.scope).toBe("openid profile email offline_access");

    await settings.stateStore.set("probe", "1");
    expect(window.sessionStorage.getItem("oidc.probe")).toBe("1");
    await settings.userStore.set("probe", "1");
    expect(window.sessionStorage.getItem("oidc.probe")).toBe("1");
  });
});

describe("OIDC auth flow", () => {
  beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
    document.documentElement.removeAttribute("data-theme");
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("prompt_none_reload_does_not_loop_and_retries_on_next_reload", async () => {
    const firstManager = makeManager();
    const firstName = renderAuth({
      manager: firstManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/invite#axi_abc",
      strict: true,
    });
    await waitFor(() => expect(firstManager.signinRedirect).toHaveBeenCalledTimes(1));
    expect(firstManager.signinRedirect).toHaveBeenCalledWith({
      prompt: "none",
      state: { returnTo: "/invite#axi_abc", silentAttempt: true },
    });
    expect(window.sessionStorage.getItem(OIDC_SILENT_ATTEMPT_KEY)).toBe("1");
    firstName.rendered.unmount();

    const secondManager = makeManager({
      signinRedirectCallback: async () => {
        throw errorResponseLike("login_required", {
          returnTo: "/invite#axi_abc",
          silentAttempt: true,
        });
      },
    });
    const second = renderAuth({
      manager: secondManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/auth/callback",
      strict: true,
    });
    let callbackResult: Awaited<ReturnType<AuthContextValue["completeOidcCallback"]>> | undefined;
    await act(async () => {
      callbackResult = await second
        .getAuth()
        .completeOidcCallback(
          "https://axongw.local:44415/auth/callback?error=login_required&state=s1",
        );
    });
    expect(callbackResult?.ok).toBe(false);
    expect(callbackResult?.silentFailure).toBe(true);
    expect(window.sessionStorage.getItem(OIDC_SILENT_ATTEMPT_KEY)).toBeNull();
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    const secondState = second.getAuth().state;
    expect(secondState.status).toBe("unauthenticated");
    expect(callbackResult?.returnTo).toBe("/invite#axi_abc");
    if (secondState.status === "unauthenticated") {
      expect(secondState.error).toBeNull();
    }
    expect(secondManager.signinRedirect).not.toHaveBeenCalled();
    second.rendered.unmount();

    const thirdManager = makeManager();
    renderAuth({
      manager: thirdManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/invite#axi_abc",
      strict: true,
    });
    await waitFor(() => expect(thirdManager.signinRedirect).toHaveBeenCalledTimes(1));
    expect(thirdManager.signinRedirect).toHaveBeenCalledWith({
      prompt: "none",
      state: { returnTo: "/invite#axi_abc", silentAttempt: true },
    });
  });

  it("interrupted_prompt_none_clears_marker_without_looping", async () => {
    window.sessionStorage.setItem(OIDC_SILENT_ATTEMPT_KEY, "1");
    const manager = makeManager();
    renderAuth({
      manager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/",
      strict: true,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    expect(window.sessionStorage.getItem(OIDC_SILENT_ATTEMPT_KEY)).toBeNull();
    expect(manager.signinRedirect).not.toHaveBeenCalled();
  });

  it("boot_runs_once_under_strict_mode", async () => {
    // Fresh load: one redirect, marker still set, status redirecting.
    const freshManager = makeManager();
    const fresh = renderAuth({
      manager: freshManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/",
      strict: true,
    });
    await waitFor(() => expect(freshManager.signinRedirect).toHaveBeenCalledTimes(1));
    await act(async () => {
      await Promise.resolve();
    });
    expect(freshManager.signinRedirect).toHaveBeenCalledTimes(1);
    expect(window.sessionStorage.getItem(OIDC_SILENT_ATTEMPT_KEY)).toBe("1");
    expect(fresh.getAuth().state.status).toBe("redirecting");
    fresh.rendered.unmount();

    // Signed-out marker: cleared, unauthenticated, no redirect.
    window.sessionStorage.clear();
    window.sessionStorage.setItem(OIDC_SIGNED_OUT_KEY, "1");
    const signedOutManager = makeManager();
    const signedOut = renderAuth({
      manager: signedOutManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/",
      strict: true,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    expect(window.sessionStorage.getItem(OIDC_SIGNED_OUT_KEY)).toBeNull();
    expect(signedOutManager.signinRedirect).not.toHaveBeenCalled();
    expect(signedOut.getAuth().state.status).toBe("unauthenticated");
    signedOut.rendered.unmount();

    // Silent-attempt marker: cleared, unauthenticated, no redirect.
    window.sessionStorage.clear();
    window.sessionStorage.setItem(OIDC_SILENT_ATTEMPT_KEY, "1");
    const interruptedManager = makeManager();
    const interrupted = renderAuth({
      manager: interruptedManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/",
      strict: true,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    expect(window.sessionStorage.getItem(OIDC_SILENT_ATTEMPT_KEY)).toBeNull();
    expect(interruptedManager.signinRedirect).not.toHaveBeenCalled();
    expect(interrupted.getAuth().state.status).toBe("unauthenticated");
  });

  it("deduplicates_concurrent_callback_exchange_under_strict_mode", async () => {
    const results: Awaited<ReturnType<AuthContextValue["completeOidcCallback"]>>[] = [];
    const manager = makeManager({
      signinRedirectCallback: async () =>
        user({ access_token: "token-abc", state: { returnTo: "/tokens", silentAttempt: true } }),
    });
    const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.url.includes("/api/v1/me")) {
        return jsonResponse(ACTIVE_ME);
      }
      return jsonResponse({}, 404);
    });
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    function CallbackConsumer() {
      const auth = useAuth();
      const authRef = useRef(auth);
      authRef.current = auth;
      const onResult = (result: Awaited<ReturnType<AuthContextValue["completeOidcCallback"]>>) => {
        results.push(result);
      };
      useEffect(() => {
        void authRef.current
          .completeOidcCallback("https://axongw.local:44415/auth/callback?code=abc&state=s1")
          .then(onResult);
      }, []);
      return <div data-testid="auth-status">{auth.state.status}</div>;
    }
    render(
      <StrictMode>
        <QueryClientProvider client={queryClient}>
          <AuthProvider
            bootstrap={OIDC_BOOTSTRAP}
            userManagerFactory={() => manager}
            fetch={fetchFn as unknown as typeof fetch}
            initialPath="/auth/callback"
          >
            <CallbackConsumer />
          </AuthProvider>
        </QueryClientProvider>
      </StrictMode>,
    );
    await waitFor(() => expect(results).toHaveLength(2));
    expect(manager.signinRedirectCallback).toHaveBeenCalledTimes(1);
    expect(results[0]?.ok).toBe(true);
    expect(results[1]?.ok).toBe(true);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
  });

  it("refresh_skips_silent_renew_when_no_refresh_token_exists", async () => {
    // Without a refresh token, a 401 ends the session without calling signinSilent.
    const managerNoRefresh = makeManager({
      getUser: async () => user({ refresh_token: null, access_token: "token-1" }),
    });
    const fetchNoRefresh = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.url.includes("/api/v1/me")) {
        return jsonResponse(ACTIVE_ME);
      }
      return problemResponse(401, "unauthenticated");
    });
    const first = renderAuth({
      manager: managerNoRefresh,
      fetchFn: fetchNoRefresh as unknown as typeof fetch,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    await act(async () => {
      await first.getAuth().apiClient.GET("/api/v1/teams");
    });
    expect(managerNoRefresh.signinSilent).not.toHaveBeenCalled();
    await waitFor(() => expect(managerNoRefresh.removeUser).toHaveBeenCalledTimes(1));
    expect(managerNoRefresh.signoutRedirect).not.toHaveBeenCalled();
    first.rendered.unmount();
    window.sessionStorage.clear();

    // With a refresh token, a 401 renews once and retries with the rotated token.
    const managerRefresh = makeManager({
      getUser: async () => user({ refresh_token: "refresh-1", access_token: "token-1" }),
      signinSilent: async () =>
        user({
          access_token: "token-2",
          refresh_token: "refresh-2",
          state: undefined,
        }),
    });
    const seenAuth: (string | null)[] = [];
    const fetchRefresh = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      const auth = request.headers.get("authorization");
      if (request.url.includes("/api/v1/me")) {
        return jsonResponse(ACTIVE_ME);
      }
      seenAuth.push(auth);
      if (auth === "Bearer token-1") {
        return problemResponse(401, "unauthenticated");
      }
      return jsonResponse({ items: [] });
    });
    const second = renderAuth({
      manager: managerRefresh,
      fetchFn: fetchRefresh as unknown as typeof fetch,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    let teamStatus = 0;
    await act(async () => {
      const result = await second.getAuth().apiClient.GET("/api/v1/teams");
      teamStatus = result.response.status;
    });
    expect(teamStatus).toBe(200);
    expect(managerRefresh.signinSilent).toHaveBeenCalledTimes(1);
    expect(seenAuth).toEqual(["Bearer token-1", "Bearer token-2"]);
  });

  it("unreachable_idp_during_renewal_keeps_the_session", async () => {
    const signinSilent = vi
      .fn<OidcUserManagerLike["signinSilent"]>()
      .mockRejectedValueOnce(new TypeError("Failed to fetch"))
      .mockRejectedValueOnce(
        Object.assign(new Error("temporarily_unavailable"), {
          name: "ErrorResponse",
          error: "temporarily_unavailable",
        }),
      )
      .mockResolvedValueOnce(
        user({ access_token: "token-2", refresh_token: "refresh-2", state: undefined }),
      );
    const manager = makeManager({
      getUser: async () => user({ access_token: "token-1", refresh_token: "refresh-1" }),
      signinSilent,
    });
    const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.url.includes("/api/v1/me")) {
        return jsonResponse(ACTIVE_ME);
      }
      if (request.headers.get("authorization") === "Bearer token-2") {
        return jsonResponse({ items: [] });
      }
      return problemResponse(401, "unauthenticated");
    });
    const auth = renderAuth({ manager, fetchFn: fetchFn as unknown as typeof fetch });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );

    await act(async () => {
      await expect(auth.getAuth().apiClient.GET("/api/v1/teams")).rejects.toMatchObject({
        code: "network_error",
      });
    });
    expect(auth.getAuth().state.status).toBe("authenticated");

    await act(async () => {
      await expect(auth.getAuth().apiClient.GET("/api/v1/teams")).rejects.toMatchObject({
        code: "network_error",
      });
    });
    expect(auth.getAuth().state.status).toBe("authenticated");

    let status = 0;
    await act(async () => {
      const result = await auth.getAuth().apiClient.GET("/api/v1/teams");
      status = result.response.status;
    });
    expect(status).toBe(200);
    expect(signinSilent).toHaveBeenCalledTimes(3);
    expect(manager.removeUser).not.toHaveBeenCalled();
    expect(manager.signoutRedirect).not.toHaveBeenCalled();
    expect(auth.getAuth().state.status).toBe("authenticated");
  });

  it("concurrent_refused_renewals_end_the_session_once_without_leaving_the_page", async () => {
    const manager = makeManager({
      getUser: async () => user({ access_token: "token-1", refresh_token: "refresh-1" }),
      signinSilent: async () => {
        throw Object.assign(new Error("invalid_grant"), {
          name: "ErrorResponse",
          error: "invalid_grant",
        });
      },
    });
    const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.url.includes("/api/v1/me")) {
        return jsonResponse(ACTIVE_ME);
      }
      return problemResponse(401, "unauthenticated");
    });
    const auth = renderAuth({ manager, fetchFn: fetchFn as unknown as typeof fetch });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    await act(async () => {
      await Promise.all([
        auth.getAuth().apiClient.GET("/api/v1/teams"),
        auth.getAuth().apiClient.GET("/api/v1/tokens"),
        auth.getAuth().apiClient.GET("/api/v1/admin/audit"),
      ]);
    });
    await waitFor(() => expect(manager.revokeTokens).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(manager.removeUser).toHaveBeenCalledTimes(1));
    expect(manager.signinSilent).toHaveBeenCalledTimes(1);
    // Going to the end-session endpoint would reload the app and lose the page and the reason.
    expect(manager.signoutRedirect).not.toHaveBeenCalled();
    expect(window.sessionStorage.getItem(OIDC_SIGNED_OUT_KEY)).toBeNull();
    expect(auth.getAuth().state).toMatchObject({
      status: "unauthenticated",
      error: { code: "unauthenticated", requestId: "req-1" },
    });
  });

  it("sign_out_revokes_refresh_token_and_prevents_immediate_bounce", async () => {
    const manager = makeManager({
      getUser: async () =>
        user({ access_token: "token-1", refresh_token: "refresh-1", id_token: "id-1" }),
    });
    const fetchFn = vi.fn(async () => jsonResponse(ACTIVE_ME));
    const first = renderAuth({ manager, fetchFn: fetchFn as unknown as typeof fetch });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    await act(async () => {
      await first.getAuth().signOut();
    });
    expect(manager.revokeTokens).toHaveBeenCalledWith(["refresh_token"]);
    expect(manager.removeUser).toHaveBeenCalledTimes(1);
    expect(window.sessionStorage.getItem(OIDC_SIGNED_OUT_KEY)).toBe("1");
    expect(manager.signoutRedirect).toHaveBeenCalledWith({ id_token_hint: "id-1" });
    first.rendered.unmount();

    // Revocation failing still removes the user and redirects to the IdP.
    window.sessionStorage.clear();
    const failingManager = makeManager({
      getUser: async () =>
        user({ access_token: "token-1", refresh_token: "refresh-1", id_token: "id-2" }),
      revokeTokens: async () => {
        throw new Error("revocation failed");
      },
    });
    const second = renderAuth({
      manager: failingManager,
      fetchFn: fetchFn as unknown as typeof fetch,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    await act(async () => {
      await second.getAuth().signOut();
    });
    expect(failingManager.revokeTokens).toHaveBeenCalledTimes(1);
    expect(failingManager.removeUser).toHaveBeenCalledTimes(1);
    expect(failingManager.signoutRedirect).toHaveBeenCalledWith({ id_token_hint: "id-2" });
    expect(window.sessionStorage.getItem(OIDC_SIGNED_OUT_KEY)).toBe("1");
    second.rendered.unmount();

    // Remounting after sign-out clears the marker and does not bounce to the IdP.
    const freshManager = makeManager();
    const third = renderAuth({
      manager: freshManager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/",
      strict: true,
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    expect(window.sessionStorage.getItem(OIDC_SIGNED_OUT_KEY)).toBeNull();
    expect(freshManager.signinRedirect).not.toHaveBeenCalled();
    third.rendered.unmount();
  });

  it("failed_interactive_sign_in_keeps_its_error", async () => {
    const manager = makeManager({
      signinRedirectCallback: async () => {
        throw errorResponseLike("access_denied", { returnTo: "/tokens" });
      },
    });
    const auth = renderAuth({
      manager,
      fetchFn: vi.fn() as unknown as typeof fetch,
      initialPath: "/auth/callback",
    });
    await act(async () => {
      await auth.getAuth().completeOidcCallback("https://axongw.local:44415/auth/callback?error=x");
    });
    expect(auth.getAuth().state).toEqual({ status: "unauthenticated", error: "access_denied" });
  });

  it("sign_out_sets_the_marker_before_revocation_finishes", async () => {
    const manager = makeManager({
      getUser: async () => user(),
      revokeTokens: () => new Promise<void>(() => undefined),
    });
    const auth = renderAuth({
      manager,
      fetchFn: vi.fn(async () => jsonResponse(ACTIVE_ME)) as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));
    act(() => {
      void auth.getAuth().signOut();
    });
    expect(auth.getAuth().state.status).toBe("signing_out");
    expect(window.sessionStorage.getItem(OIDC_SIGNED_OUT_KEY)).toBe("1");
  });

  it("sign_out_offers_sign_in_again_when_the_redirect_fails", async () => {
    const manager = makeManager({
      getUser: async () => user(),
      signoutRedirect: async () => {
        throw new Error("No end session endpoint");
      },
    });
    const auth = renderAuth({
      manager,
      fetchFn: vi.fn(async () => jsonResponse(ACTIVE_ME)) as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));
    await act(async () => {
      await auth.getAuth().signOut();
    });
    expect(auth.getAuth().state).toEqual({ status: "unauthenticated", error: null });
  });

  it("back_from_the_end_session_page_restores_the_sign_in_screen", async () => {
    const manager = makeManager({
      getUser: async () => user(),
      signoutRedirect: () => new Promise<void>(() => undefined),
    });
    const auth = renderAuth({
      manager,
      fetchFn: vi.fn(async () => jsonResponse(ACTIVE_ME)) as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));
    act(() => {
      void auth.getAuth().signOut();
    });
    await waitFor(() => expect(manager.signoutRedirect).toHaveBeenCalledTimes(1));
    expect(auth.getAuth().state.status).toBe("signing_out");
    act(() => {
      window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
    });
    expect(auth.getAuth().state).toEqual({ status: "unauthenticated", error: null });
  });

  it("profile_refused_during_sign_out_does_not_offer_sign_in_early", async () => {
    let finishProfile: (response: Response) => void = () => undefined;
    let meCalls = 0;
    const fetchFn = vi.fn(async () => {
      meCalls += 1;
      if (meCalls === 1) {
        return jsonResponse(ACTIVE_ME);
      }
      return new Promise<Response>((resolve) => {
        finishProfile = resolve;
      });
    });
    const auth = renderAuth({
      manager: makeManager({
        getUser: async () => user(),
        revokeTokens: () => new Promise<void>(() => undefined),
      }),
      fetchFn: fetchFn as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));
    let refresh: Promise<void> = Promise.resolve();
    act(() => {
      refresh = auth.getAuth().refreshMe();
    });
    await waitFor(() => expect(meCalls).toBe(2));
    await act(async () => {
      void auth.getAuth().signOut();
      finishProfile(problemResponse(401, "unauthenticated"));
      await refresh;
    });
    expect(auth.getAuth().state.status).toBe("signing_out");
  });

  it("renewal_that_finishes_after_sign_out_is_revoked_and_not_used", async () => {
    const calls: string[] = [];
    let finishRenewal: (renewed: OidcUserLike) => void = () => undefined;
    const manager = makeManager({
      getUser: async () => user(),
      signinSilent: () =>
        new Promise<OidcUserLike>((resolve) => {
          finishRenewal = (renewed) => {
            calls.push("renewed");
            resolve(renewed);
          };
        }),
      revokeTokens: async () => {
        calls.push("revoked");
      },
    });
    const teamTokens: (string | null)[] = [];
    const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.url.includes("/api/v1/me")) {
        return jsonResponse(ACTIVE_ME);
      }
      teamTokens.push(request.headers.get("authorization"));
      return problemResponse(401, "unauthenticated");
    });
    const auth = renderAuth({ manager, fetchFn: fetchFn as unknown as typeof fetch });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));

    const pending = auth.getAuth().apiClient.GET("/api/v1/teams");
    await waitFor(() => expect(manager.signinSilent).toHaveBeenCalledTimes(1));
    await act(async () => {
      const signedOut = auth.getAuth().signOut();
      finishRenewal(user({ access_token: "token-2", refresh_token: "refresh-2" }));
      await Promise.all([signedOut, pending]);
    });
    // The stored user holds the rotated token once the renewal ends, so revocation must come last.
    expect(calls).toEqual(["renewed", "revoked"]);
    expect(teamTokens).toEqual(["Bearer token-1"]);

    await auth.getAuth().apiClient.GET("/api/v1/teams");
    expect(teamTokens).toEqual(["Bearer token-1", null]);
    expect(auth.getAuth().state.status).toBe("unauthenticated");
  });

  it("profile_that_arrives_after_sign_out_does_not_sign_in_again", async () => {
    let meCalls = 0;
    let finishProfile: (response: Response) => void = () => undefined;
    const fetchFn = vi.fn(async () => {
      meCalls += 1;
      if (meCalls === 1) {
        return jsonResponse(ACTIVE_ME);
      }
      return new Promise<Response>((resolve) => {
        finishProfile = resolve;
      });
    });
    const auth = renderAuth({
      manager: makeManager({ getUser: async () => user() }),
      fetchFn: fetchFn as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));
    let refresh: Promise<void> = Promise.resolve();
    act(() => {
      refresh = auth.getAuth().refreshMe();
    });
    await waitFor(() => expect(meCalls).toBe(2));
    await act(async () => {
      await auth.getAuth().signOut();
      finishProfile(jsonResponse(ACTIVE_ME));
      await refresh;
    });
    expect(auth.getAuth().state.status).toBe("unauthenticated");
  });

  it("back_from_the_idp_restores_the_sign_in_screen", async () => {
    const manager = makeManager();
    const auth = renderAuth({ manager, fetchFn: vi.fn() as unknown as typeof fetch });
    await waitFor(() => expect(manager.signinRedirect).toHaveBeenCalledTimes(1));
    expect(auth.getAuth().state.status).toBe("redirecting");

    // The page's own first load also fires pageshow, before the redirect has left the page.
    act(() => {
      window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: false }));
    });
    expect(auth.getAuth().state.status).toBe("redirecting");

    act(() => {
      window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
    });
    expect(auth.getAuth().state).toEqual({ status: "unauthenticated", error: null });
    expect(window.sessionStorage.getItem(OIDC_SILENT_ATTEMPT_KEY)).toBeNull();
  });

  it("maps_403_account_disabled_from_me_to_disabled_state", async () => {
    const manager = makeManager({
      getUser: async () => user({ access_token: "token-1", refresh_token: "refresh-1" }),
    });
    const fetchFn = vi.fn(async () => problemResponse(403, "account_disabled", "req-403"));
    const auth = renderAuth({ manager, fetchFn: fetchFn as unknown as typeof fetch });
    await waitFor(() => expect(screen.getByTestId("auth-status")).toHaveTextContent("disabled"));
    const state = auth.getAuth().state;
    expect(state.status).toBe("disabled");
    if (state.status === "disabled") {
      expect(state.problem).toBeInstanceOf(ApiProblemError);
      expect(state.problem?.code).toBe("account_disabled");
      expect(state.problem?.requestId).toBe("req-403");
    }
  });

  it("refresh_keeps_an_active_user_on_the_page_and_survives_a_transient_failure", async () => {
    let meCalls = 0;
    let finishPending: (response: Response) => void = () => undefined;
    const fetchFn = vi.fn(async () => {
      meCalls += 1;
      if (meCalls === 2) {
        return new Promise<Response>((resolve) => {
          finishPending = resolve;
        });
      }
      if (meCalls === 3) {
        return problemResponse(503, "service_unavailable", "req-503");
      }
      if (meCalls === 4) {
        throw new TypeError("Failed to fetch");
      }
      return jsonResponse(ACTIVE_ME);
    });
    const auth = renderAuth({
      manager: makeManager({
        getUser: async () => user({ access_token: "token-1", refresh_token: "refresh-1" }),
      }),
      fetchFn: fetchFn as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));

    let refresh: Promise<void> = Promise.resolve();
    act(() => {
      refresh = auth.getAuth().refreshMe();
    });
    await waitFor(() => expect(meCalls).toBe(2));
    expect(auth.getAuth().state.status).toBe("authenticated");
    await act(async () => {
      finishPending(jsonResponse(ACTIVE_ME));
      await refresh;
    });
    expect(auth.getAuth().state.status).toBe("authenticated");

    await act(async () => {
      await auth.getAuth().refreshMe();
    });
    expect(auth.getAuth().state).toEqual({ status: "authenticated", me: ACTIVE_ME });

    await act(async () => {
      await auth.getAuth().refreshMe();
    });
    expect(auth.getAuth().state).toEqual({ status: "authenticated", me: ACTIVE_ME });
  });

  it("refresh_applies_a_new_role_and_a_disabled_account", async () => {
    let meCalls = 0;
    const demoted = {
      ...ACTIVE_ME,
      user: { ...ACTIVE_ME.user, role: "member" as const },
    };
    const fetchFn = vi.fn(async () => {
      meCalls += 1;
      if (meCalls === 2) {
        return jsonResponse(demoted);
      }
      if (meCalls === 3) {
        return problemResponse(403, "account_disabled", "req-403");
      }
      return jsonResponse(ACTIVE_ME);
    });
    const auth = renderAuth({
      manager: makeManager({
        getUser: async () => user({ access_token: "token-1", refresh_token: "refresh-1" }),
      }),
      fetchFn: fetchFn as unknown as typeof fetch,
    });
    await waitFor(() => expect(auth.getAuth().state.status).toBe("authenticated"));

    await act(async () => {
      await auth.getAuth().refreshMe();
    });
    expect(auth.getAuth().state).toEqual({ status: "authenticated", me: demoted });

    await act(async () => {
      await auth.getAuth().refreshMe();
    });
    expect(auth.getAuth().state.status).toBe("disabled");
  });

  it("keeps_error_state_with_retry_on_503_from_me", async () => {
    let meCalls = 0;
    const manager = makeManager({
      getUser: async () => user({ access_token: "token-1", refresh_token: "refresh-1" }),
    });
    const fetchFn = vi.fn(async () => {
      meCalls += 1;
      if (meCalls === 1) {
        return problemResponse(503, "service_unavailable", "req-503");
      }
      return jsonResponse(ACTIVE_ME);
    });
    const auth = renderAuth({ manager, fetchFn: fetchFn as unknown as typeof fetch });
    await waitFor(() => expect(screen.getByTestId("auth-status")).toHaveTextContent("error"));
    const state = auth.getAuth().state;
    expect(state.status).toBe("error");
    if (state.status === "error") {
      expect(isApiProblemError(state.error)).toBe(true);
      expect(state.error.code).toBe("service_unavailable");
    }
    expect(manager.removeUser).not.toHaveBeenCalled();
    expect(manager.signoutRedirect).not.toHaveBeenCalled();

    await act(async () => {
      await auth.getAuth().refreshMe();
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    expect(manager.removeUser).not.toHaveBeenCalled();
  });
});
