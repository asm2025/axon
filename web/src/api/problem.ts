import type { components } from "@/api/schema";

export type ApiErrorCode = components["schemas"]["ErrorCode"] | "network_error" | "unknown";

export interface ApiProblemInit {
  status: number;
  code: ApiErrorCode;
  title: string;
  requestId: string | null;
  detail: string | null;
  teams: string[] | null;
  retryAfterSeconds: number | null;
  shouldRetry?: boolean | null;
}

export class ApiProblemError extends Error {
  readonly status: number;
  readonly code: ApiErrorCode;
  readonly title: string;
  readonly requestId: string | null;
  readonly detail: string | null;
  readonly teams: string[] | null;
  readonly retryAfterSeconds: number | null;
  readonly shouldRetry: boolean | null;

  constructor(init: ApiProblemInit) {
    super(init.title);
    this.name = "ApiProblemError";
    this.status = init.status;
    this.code = init.code;
    this.title = init.title;
    this.requestId = init.requestId;
    this.detail = init.detail;
    this.teams = init.teams;
    this.retryAfterSeconds = init.retryAfterSeconds;
    this.shouldRetry = init.shouldRetry ?? null;
  }
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return value as Record<string, unknown>;
  }
  return null;
}

function readNonEmptyString(record: Record<string, unknown> | null, key: string): string | null {
  if (record === null) {
    return null;
  }
  const value = record[key];
  return typeof value === "string" && value.length > 0 ? value : null;
}

function readRetryAfter(response?: Response): number | null {
  if (response === undefined) {
    return null;
  }
  const header = response.headers.get("retry-after");
  if (header === null || header.trim().length === 0) {
    return null;
  }
  const seconds = Number(header);
  return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
}

function readShouldRetry(response?: Response): boolean | null {
  if (response === undefined) {
    return null;
  }
  const header = response.headers.get("x-should-retry");
  if (header === "false") {
    return false;
  }
  if (header === "true") {
    return true;
  }
  return null;
}

function readTeams(record: Record<string, unknown> | null): string[] | null {
  if (record === null) {
    return null;
  }
  const teams = record.teams;
  if (!Array.isArray(teams)) {
    return null;
  }
  return teams.filter((item): item is string => typeof item === "string");
}

export function toApiProblemError(body: unknown, response?: Response): ApiProblemError {
  const record = asRecord(body);
  const bodyStatus = record?.status;
  const status =
    typeof bodyStatus === "number" ? bodyStatus : response !== undefined ? response.status : 0;
  const code = readNonEmptyString(record, "code") ?? "unknown";
  const title =
    readNonEmptyString(record, "title") ??
    (response !== undefined && response.statusText.length > 0
      ? response.statusText
      : `Request failed with status ${status}`);
  const requestId =
    readNonEmptyString(record, "request_id") ??
    (response !== undefined
      ? readNonEmptyString({ value: response.headers.get("x-request-id") }, "value")
      : null);
  return new ApiProblemError({
    status,
    code: code as ApiErrorCode,
    title,
    requestId,
    detail: readNonEmptyString(record, "detail"),
    teams: readTeams(record),
    retryAfterSeconds: readRetryAfter(response),
    shouldRetry: readShouldRetry(response),
  });
}

export function toNetworkProblemError(): ApiProblemError {
  return new ApiProblemError({
    status: 0,
    code: "network_error",
    title: "axon could not be reached.",
    requestId: null,
    detail: null,
    teams: null,
    retryAfterSeconds: null,
    shouldRetry: null,
  });
}

export function isApiProblemError(value: unknown): value is ApiProblemError {
  return value instanceof ApiProblemError;
}

/** The thing asked for is gone or no longer visible, so a cached copy of it must not stay on screen. */
export function isGoneProblem(problem: ApiProblemError): boolean {
  return problem.status === 403 || problem.status === 404;
}

export function isTransientProblem(problem: ApiProblemError): boolean {
  if (problem.code === "network_error") {
    return true;
  }
  if (
    problem.shouldRetry === false ||
    problem.code === "quota_exceeded" ||
    problem.code === "provider_auth_failed"
  ) {
    return false;
  }
  return problem.status === 408 || problem.status === 429 || problem.status >= 500;
}
