import { describe, expect, it } from "vitest";
import {
  ApiProblemError,
  isApiProblemError,
  isTransientProblem,
  toApiProblemError,
  toNetworkProblemError,
} from "@/api/problem";

describe("problem parser", () => {
  it("parses_problem_json_with_request_id_detail_teams_and_retry_after", () => {
    const response = new Response("", {
      status: 429,
      headers: { "retry-after": "30" },
    });
    const error = toApiProblemError(
      {
        type: "urn:axon:problem:sole_team_owner",
        title: "Sole team owner",
        status: 409,
        code: "sole_team_owner",
        detail: "Add another owner first.",
        request_id: "req-1",
        teams: ["team-a", "team-b"],
      },
      response,
    );
    expect(error).toBeInstanceOf(ApiProblemError);
    expect(isApiProblemError(error)).toBe(true);
    expect(error.status).toBe(409);
    expect(error.code).toBe("sole_team_owner");
    expect(error.title).toBe("Sole team owner");
    expect(error.requestId).toBe("req-1");
    expect(error.detail).toBe("Add another owner first.");
    expect(error.teams).toEqual(["team-a", "team-b"]);
    expect(error.retryAfterSeconds).toBe(30);
    expect(error.shouldRetry).toBeNull();
  });

  it("parses_x_should_retry_header", () => {
    const response = new Response("", {
      status: 502,
      headers: { "x-should-retry": "false" },
    });
    const error = toApiProblemError(
      {
        type: "urn:axon:problem:provider_auth_failed",
        title: "Provider authentication failed",
        status: 502,
        code: "provider_auth_failed",
      },
      response,
    );
    expect(error.shouldRetry).toBe(false);
    const ok = toApiProblemError({}, new Response("", { headers: { "x-should-retry": "true" } }));
    expect(ok.shouldRetry).toBe(true);
  });

  it("isTransientProblem_refuses_quota_exceeded_and_should_retry_false", () => {
    const quota = toApiProblemError(
      {
        type: "urn:axon:problem:quota_exceeded",
        title: "Quota exceeded",
        status: 429,
        code: "quota_exceeded",
      },
      new Response("", { status: 429 }),
    );
    expect(isTransientProblem(quota)).toBe(false);
    const refused = new ApiProblemError({
      status: 503,
      code: "no_capable_provider",
      title: "No capable provider",
      requestId: null,
      detail: null,
      teams: null,
      retryAfterSeconds: null,
      shouldRetry: false,
    });
    expect(isTransientProblem(refused)).toBe(false);
    const retryable = new ApiProblemError({
      status: 503,
      code: "service_unavailable",
      title: "Service unavailable",
      requestId: null,
      detail: null,
      teams: null,
      retryAfterSeconds: null,
      shouldRetry: null,
    });
    expect(isTransientProblem(retryable)).toBe(true);
  });

  it("falls_back_to_x_request_id_header_when_body_omits_it", () => {
    const response = new Response("", {
      status: 401,
      headers: { "x-request-id": "hdr-7" },
    });
    const error = toApiProblemError(
      {
        type: "urn:axon:problem:unauthenticated",
        title: "Unauthenticated",
        status: 401,
        code: "unauthenticated",
      },
      response,
    );
    expect(error.requestId).toBe("hdr-7");
    expect(error.detail).toBeNull();
    expect(error.teams).toBeNull();
    expect(error.retryAfterSeconds).toBeNull();
  });

  it("wraps_non_problem_responses_with_unknown_code_and_status", () => {
    const response = new Response("<html>bad gateway</html>", { status: 502 });
    const error = toApiProblemError("<html>bad gateway</html>", response);
    expect(error.code).toBe("unknown");
    expect(error.status).toBe(502);
    expect(error.requestId).toBeNull();
    expect(error.title.length).toBeGreaterThan(0);
  });

  it("network_problem_error_has_status_zero_and_network_error_code", () => {
    const error = toNetworkProblemError();
    expect(error).toBeInstanceOf(ApiProblemError);
    expect(error.status).toBe(0);
    expect(error.code).toBe("network_error");
    expect(error.requestId).toBeNull();
    expect(error.teams).toBeNull();
    expect(error.retryAfterSeconds).toBeNull();
  });
});
