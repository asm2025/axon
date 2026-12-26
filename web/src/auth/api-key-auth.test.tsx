import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiProblemError } from "@/api/problem";
import { AuthProvider } from "@/auth/auth-provider";
import { useAuth, type AuthContextValue } from "@/auth/auth-context";
import { API_KEY_STORAGE_KEY } from "@/auth/storage";
import type { BootstrapConfig } from "@/config/runtime";

const API_KEY_BOOTSTRAP: BootstrapConfig = {
  runtime: { apiBaseUrl: "https://axongw.local:44410", env: "development" },
  auth: { mode: "api_key", oidc: null },
};

const VALID_KEY = `axk_${"a".repeat(43)}`;
const BAD_KEY = `axk_${"b".repeat(43)}`;

const ACTIVE_ME = {
  user: {
    created_at: "2026-01-01T00:00:00Z",
    display_name: "Local Admin",
    email: null,
    email_verified: false,
    id: "local",
    role: "admin",
    status: "active",
  },
  teams: [],
  account_url: null,
};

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

function renderApiKey(fetchFn: typeof fetch) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const captured: { current: AuthContextValue | null } = { current: null };
  function Capture() {
    const value = useAuth();
    captured.current = value;
    return <div data-testid="auth-status">{value.state.status}</div>;
  }
  const rendered = render(
    <QueryClientProvider client={queryClient}>
      <AuthProvider bootstrap={API_KEY_BOOTSTRAP} fetch={fetchFn} initialPath="/">
        <Capture />
      </AuthProvider>
    </QueryClientProvider>,
  );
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

describe("api_key auth mode", () => {
  beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("stores_local_key_in_session_storage_only_never_local_storage", async () => {
    const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (
        request.url.includes("/api/v1/me") &&
        request.headers.get("authorization") === `Bearer ${VALID_KEY}`
      ) {
        return jsonResponse(ACTIVE_ME);
      }
      return problemResponse(401, "unauthenticated");
    });
    const auth = renderApiKey(fetchFn as unknown as typeof fetch);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );

    let result: ApiProblemError | null = null;
    await act(async () => {
      result = await auth.getAuth().signInApiKey(VALID_KEY);
    });
    expect(result).toBeNull();
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBe(VALID_KEY);
    expect(window.localStorage.length).toBe(0);
  });

  it("wrong_key_returns_401_and_does_not_persist", async () => {
    const fetchFn = vi.fn(async () => problemResponse(401, "unauthenticated", "req-77"));
    const auth = renderApiKey(fetchFn as unknown as typeof fetch);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );

    const result = await act(async () => auth.getAuth().signInApiKey(BAD_KEY));
    expect(result).toBeInstanceOf(ApiProblemError);
    expect(result?.code).toBe("unauthenticated");
    expect(result?.requestId).toBe("req-77");
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBeNull();
    expect(window.sessionStorage.length).toBe(0);
    expect(auth.getAuth().state.status).toBe("unauthenticated");
    expect(fetchFn).toHaveBeenCalledTimes(1);
  });

  it("key_that_no_header_can_carry_reads_as_a_wrong_key", async () => {
    const fetchFn = vi.fn(async () => jsonResponse(ACTIVE_ME));
    const auth = renderApiKey(fetchFn as unknown as typeof fetch);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );

    for (const key of ["axk_1a2b3c4d\u2022\u2022\u2022", `${VALID_KEY}\u200b`, "  "]) {
      const result = await act(async () => auth.getAuth().signInApiKey(key));
      expect(result?.code).toBe("unauthenticated");
    }
    expect(fetchFn).not.toHaveBeenCalled();
    expect(window.sessionStorage.length).toBe(0);
  });

  it("pasted_key_is_stored_without_surrounding_whitespace", async () => {
    const auth = renderApiKey(
      vi.fn(async () => jsonResponse(ACTIVE_ME)) as unknown as typeof fetch,
    );
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    await act(async () => {
      await auth.getAuth().signInApiKey(` ${VALID_KEY}\n`);
    });
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBe(VALID_KEY);
  });

  it("restores_valid_key_on_reload_and_clears_invalid_key", async () => {
    window.sessionStorage.setItem(API_KEY_STORAGE_KEY, VALID_KEY);
    const validFetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.headers.get("authorization") === `Bearer ${VALID_KEY}`) {
        return jsonResponse(ACTIVE_ME);
      }
      return problemResponse(401, "unauthenticated");
    });
    const first = renderApiKey(validFetch as unknown as typeof fetch);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBe(VALID_KEY);
    first.rendered.unmount();

    window.sessionStorage.clear();
    window.sessionStorage.setItem(API_KEY_STORAGE_KEY, BAD_KEY);
    const invalidFetch = vi.fn(async () => problemResponse(401, "unauthenticated"));
    const second = renderApiKey(invalidFetch as unknown as typeof fetch);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBeNull();
    second.rendered.unmount();
  });

  it("sign_out_clears_session_storage_and_query_cache", async () => {
    const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = asRequest(input, init);
      if (request.headers.get("authorization") === `Bearer ${VALID_KEY}`) {
        return jsonResponse(ACTIVE_ME);
      }
      return problemResponse(401, "unauthenticated");
    });
    const auth = renderApiKey(fetchFn as unknown as typeof fetch);
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("unauthenticated"),
    );
    await act(async () => {
      await auth.getAuth().signInApiKey(VALID_KEY);
    });
    await waitFor(() =>
      expect(screen.getByTestId("auth-status")).toHaveTextContent("authenticated"),
    );
    auth.queryClient.setQueryData(["probe"], { value: 1 });
    expect(auth.queryClient.getQueryData(["probe"])).toEqual({ value: 1 });

    await act(async () => {
      await auth.getAuth().signOut();
    });
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBeNull();
    expect(auth.queryClient.getQueryData(["probe"])).toBeUndefined();
    expect(auth.getAuth().state.status).toBe("unauthenticated");
    expect(window.localStorage.length).toBe(0);
  });
});
