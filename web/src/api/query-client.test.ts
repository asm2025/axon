import { describe, expect, it } from "vitest";
import { ApiProblemError, type ApiErrorCode } from "@/api/problem";
import { shouldRetryQuery } from "@/api/query-client";

function problem(status: number, code: ApiErrorCode): ApiProblemError {
  return new ApiProblemError({
    status,
    code,
    title: code,
    requestId: null,
    detail: null,
    teams: null,
    retryAfterSeconds: null,
  });
}

describe("query retry policy", () => {
  it("query_retry_policy_retries_only_transient_problems", () => {
    expect(shouldRetryQuery(0, new TypeError("Failed to fetch"))).toBe(true);
    expect(shouldRetryQuery(0, problem(0, "network_error"))).toBe(true);
    expect(shouldRetryQuery(0, problem(408, "request_timeout"))).toBe(true);
    expect(shouldRetryQuery(0, problem(500, "internal"))).toBe(true);
    expect(shouldRetryQuery(0, problem(503, "service_unavailable"))).toBe(true);
    expect(shouldRetryQuery(0, problem(502, "provider_failed"))).toBe(true);
    expect(shouldRetryQuery(0, problem(504, "provider_timeout"))).toBe(true);

    expect(shouldRetryQuery(0, problem(502, "provider_auth_failed"))).toBe(false);
    const noRetry = new ApiProblemError({
      status: 503,
      code: "no_capable_provider",
      title: "No capable provider",
      requestId: null,
      detail: null,
      teams: null,
      retryAfterSeconds: null,
      shouldRetry: false,
    });
    expect(shouldRetryQuery(0, noRetry)).toBe(false);

    expect(shouldRetryQuery(0, problem(400, "bad_request"))).toBe(false);
    expect(shouldRetryQuery(0, problem(401, "unauthenticated"))).toBe(false);
    expect(shouldRetryQuery(0, problem(403, "forbidden"))).toBe(false);
    expect(shouldRetryQuery(0, problem(404, "not_found"))).toBe(false);
    expect(shouldRetryQuery(0, problem(409, "conflict"))).toBe(false);
    expect(shouldRetryQuery(0, problem(422, "validation_failed"))).toBe(false);
    expect(shouldRetryQuery(0, problem(429, "rate_limited"))).toBe(false);

    expect(shouldRetryQuery(3, problem(503, "service_unavailable"))).toBe(false);
    expect(shouldRetryQuery(3, new TypeError("Failed to fetch"))).toBe(false);
  });
});
