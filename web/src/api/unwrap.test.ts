import { describe, expect, it } from "vitest";
import { ApiProblemError } from "@/api/problem";
import { asProblem, unwrap, unwrapVoid } from "@/api/unwrap";

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("unwrap", () => {
  it("unwrap_returns_data_and_throws_the_problem", () => {
    const data = { id: "u-1", display_name: "Mia Member" };
    const ok = unwrap({ data, response: jsonResponse(data) });
    expect(ok).toEqual(data);

    const problemBody = {
      type: "urn:axon:problem:conflict",
      title: "conflict",
      status: 409,
      code: "conflict",
      request_id: "req-409",
    };
    let caught: unknown;
    try {
      unwrap({
        error: problemBody,
        response: jsonResponse(problemBody, 409),
      });
    } catch (error) {
      caught = error;
    }
    expect(caught).toBeInstanceOf(ApiProblemError);
    expect(caught).toMatchObject({ code: "conflict", requestId: "req-409", status: 409 });

    expect(() => unwrapVoid({ response: new Response(null, { status: 204 }) })).not.toThrow();
  });

  it("as_problem_keeps_problems_and_maps_the_rest_to_network_error", () => {
    const existing = new ApiProblemError({
      status: 404,
      code: "not_found",
      title: "not_found",
      requestId: "req-1",
      detail: null,
      teams: null,
      retryAfterSeconds: null,
    });
    expect(asProblem(existing)).toBe(existing);
    expect(asProblem(new TypeError("Failed to fetch"))).toMatchObject({ code: "network_error" });
  });
});
