import { describe, expect, it, vi } from "vitest";
import { createApiClient } from "@/api/client";
import { toNetworkProblemError } from "@/api/problem";

type FetchArgs = Parameters<typeof fetch>;

function asRequest(input: FetchArgs[0], init?: FetchArgs[1]): Request {
  if (input instanceof Request) {
    return input;
  }
  return new Request(input, init);
}

function problemResponse(
  status: number,
  code: string,
  requestId: string | null = "req-1",
): Response {
  return new Response(
    JSON.stringify({
      type: `urn:axon:problem:${code}`,
      title: code === "unauthenticated" ? "Unauthenticated" : "Error",
      status,
      code,
      request_id: requestId,
    }),
    {
      status,
      headers: { "content-type": "application/problem+json" },
    },
  );
}

function okResponse(status = 200, body: unknown = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

describe("createApiClient", () => {
  it("attaches_bearer_token_when_present_and_omits_when_null", async () => {
    const seen: (string | null)[] = [];
    const fetchMock = vi.fn(async (input: FetchArgs[0], init?: FetchArgs[1]) => {
      const request = asRequest(input, init);
      seen.push(request.headers.get("authorization"));
      return okResponse();
    });
    const withToken = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => "token-1",
      renewSession: vi.fn(async () => null),
      onUnauthorized: vi.fn(),
      fetch: fetchMock as unknown as typeof fetch,
    });
    await withToken.GET("/api/v1/me");
    expect(seen[0]).toBe("Bearer token-1");

    const withoutToken = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => null,
      renewSession: vi.fn(async () => null),
      onUnauthorized: vi.fn(),
      fetch: fetchMock as unknown as typeof fetch,
    });
    await withoutToken.GET("/api/v1/me");
    expect(seen[1]).toBeNull();
  });

  it("retries_post_with_json_body_after_single_401_renewal", async () => {
    const calls: { auth: string | null; body: string }[] = [];
    const fetchMock = vi.fn(async (input: FetchArgs[0], init?: FetchArgs[1]) => {
      const request = asRequest(input, init);
      calls.push({
        auth: request.headers.get("authorization"),
        body: await request.clone().text(),
      });
      if (calls.length === 1) {
        return problemResponse(401, "unauthenticated");
      }
      return okResponse(201, {});
    });
    const renewSession = vi.fn(async () => "token-2");
    let currentToken = "token-1";
    const client = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => currentToken,
      renewSession: async () => {
        currentToken = "token-2";
        return renewSession();
      },
      onUnauthorized: vi.fn(),
      fetch: fetchMock as unknown as typeof fetch,
    });

    const result = await client.POST("/api/v1/teams", { body: { name: "core" } });
    expect(result.response.status).toBe(201);
    expect(renewSession).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(2);
    expect(calls[0]?.auth).toBe("Bearer token-1");
    expect(calls[0]?.body).toBe('{"name":"core"}');
    expect(calls[1]?.auth).toBe("Bearer token-2");
    expect(calls[1]?.body).toBe('{"name":"core"}');
  });

  it("concurrent_401s_share_one_renewal_call", async () => {
    let currentToken = "token-1";
    const renewal = deferred<string | null>();
    const renewSession = vi.fn(() => renewal.promise);
    const retries: (string | null)[] = [];
    const fetchMock = vi.fn(async (input: FetchArgs[0], init?: FetchArgs[1]) => {
      const request = asRequest(input, init);
      const auth = request.headers.get("authorization");
      if (auth === "Bearer token-1") {
        return problemResponse(401, "unauthenticated");
      }
      retries.push(auth);
      return okResponse();
    });
    const client = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => currentToken,
      renewSession,
      onUnauthorized: vi.fn(),
      fetch: fetchMock as unknown as typeof fetch,
    });

    const requests = [
      client.GET("/api/v1/me"),
      client.GET("/api/v1/teams"),
      client.GET("/api/v1/tokens"),
    ];
    await vi.waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(3));
    await vi.waitFor(() => expect(renewSession).toHaveBeenCalledTimes(1));
    currentToken = "token-2";
    renewal.resolve("token-2");
    const results = await Promise.all(requests);

    expect(renewSession).toHaveBeenCalledTimes(1);
    for (const result of results) {
      expect(result.response.status).toBe(200);
    }
    expect(retries).toEqual(["Bearer token-2", "Bearer token-2", "Bearer token-2"]);
  });

  it("late_401_with_stale_token_reuses_rotated_token_without_second_renewal", async () => {
    let currentToken = "token-1";
    const renewSession = vi.fn(async () => {
      currentToken = "token-2";
      return "token-2";
    });
    const slowB = deferred<Response>();
    const seen: { url: string; auth: string | null }[] = [];
    const fetchMock = vi.fn(async (input: FetchArgs[0], init?: FetchArgs[1]) => {
      const request = asRequest(input, init);
      const auth = request.headers.get("authorization");
      seen.push({ url: request.url, auth });
      if (auth === "Bearer token-1") {
        if (request.url.includes("/api/v1/teams")) {
          return slowB.promise;
        }
        return problemResponse(401, "unauthenticated");
      }
      return okResponse();
    });
    const client = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => currentToken,
      renewSession,
      onUnauthorized: vi.fn(),
      fetch: fetchMock as unknown as typeof fetch,
    });

    const requestA = client.GET("/api/v1/me");
    const requestB = client.GET("/api/v1/teams");

    await vi.waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(3));
    await vi.waitFor(() =>
      expect(seen.some((entry) => entry.auth === "Bearer token-2")).toBe(true),
    );
    expect((await requestA).response.status).toBe(200);
    expect(currentToken).toBe("token-2");

    slowB.resolve(problemResponse(401, "unauthenticated"));
    const resultB = await requestB;
    expect(resultB.response.status).toBe(200);
    expect(renewSession).toHaveBeenCalledTimes(1);
    const retryB = seen.find(
      (entry) => entry.url.includes("/api/v1/teams") && entry.auth === "Bearer token-2",
    );
    expect(retryB).toBeDefined();
  });

  it("calls_on_unauthorized_when_renewal_returns_null_or_retry_still_401", async () => {
    const onUnauthorized = vi.fn();
    const nullRenew = vi.fn(async () => null);
    const fetchAlways401 = vi.fn(async () => problemResponse(401, "unauthenticated", "req-null"));
    const nullClient = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => "token-1",
      renewSession: nullRenew,
      onUnauthorized,
      fetch: fetchAlways401 as unknown as typeof fetch,
    });
    const nullResult = await nullClient.GET("/api/v1/me");
    expect(nullResult.response.status).toBe(401);
    expect(nullRenew).toHaveBeenCalledTimes(1);
    expect(fetchAlways401).toHaveBeenCalledTimes(1);
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(nullResult.error?.request_id).toBe("req-null");
    expect(nullResult.error?.code).toBe("unauthenticated");

    onUnauthorized.mockClear();
    let currentToken = "token-1";
    const rotateRenew = vi.fn(async () => "token-2");
    const fetchStill401 = vi.fn(async (input: FetchArgs[0], init?: FetchArgs[1]) => {
      const request = asRequest(input, init);
      return problemResponse(401, "unauthenticated", request.headers.get("authorization"));
    });
    const retryClient = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => currentToken,
      renewSession: async () => {
        currentToken = "token-2";
        return rotateRenew();
      },
      onUnauthorized,
      fetch: fetchStill401 as unknown as typeof fetch,
    });
    const retryResult = await retryClient.GET("/api/v1/me");
    expect(retryResult.response.status).toBe(401);
    expect(rotateRenew).toHaveBeenCalledTimes(1);
    expect(fetchStill401).toHaveBeenCalledTimes(2);
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
    expect(retryResult.error?.code).toBe("unauthenticated");
  });

  it("rejected_renewal_propagates_without_on_unauthorized", async () => {
    const onUnauthorized = vi.fn();
    const networkError = toNetworkProblemError();
    const rejections: ((reason: unknown) => void)[] = [];
    const renewSession = vi.fn(
      () =>
        new Promise<string | null>((_resolve, reject) => {
          rejections.push(reject);
        }),
    );
    const fetchMock = vi.fn(async () => problemResponse(401, "unauthenticated"));
    const client = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => "token-1",
      renewSession,
      onUnauthorized,
      fetch: fetchMock as unknown as typeof fetch,
    });

    const first = client.GET("/api/v1/me");
    const second = client.GET("/api/v1/teams");
    await vi.waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    await vi.waitFor(() => expect(renewSession).toHaveBeenCalledTimes(1));
    rejections[0]?.(networkError);

    await expect(first).rejects.toBe(networkError);
    await expect(second).rejects.toBe(networkError);
    expect(renewSession).toHaveBeenCalledTimes(1);
    expect(onUnauthorized).not.toHaveBeenCalled();

    const later = client.GET("/api/v1/me");
    await vi.waitFor(() => expect(renewSession).toHaveBeenCalledTimes(2));
    rejections[1]?.(networkError);
    await expect(later).rejects.toBe(networkError);
    expect(onUnauthorized).not.toHaveBeenCalled();
  });

  it("does_not_renew_when_original_request_had_no_authorization_header", async () => {
    const renewSession = vi.fn(async () => "token-2");
    const onUnauthorized = vi.fn();
    const fetchMock = vi.fn(async () => problemResponse(401, "unauthenticated"));
    const client = createApiClient({
      baseUrl: "https://axongw.local:44410",
      getAccessToken: () => null,
      renewSession,
      onUnauthorized,
      fetch: fetchMock as unknown as typeof fetch,
    });

    const result = await client.GET("/api/v1/me");
    expect(result.response.status).toBe(401);
    expect(renewSession).not.toHaveBeenCalled();
    expect(onUnauthorized).not.toHaveBeenCalled();
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});
