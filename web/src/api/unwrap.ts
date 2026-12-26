import {
  ApiProblemError,
  isApiProblemError,
  toApiProblemError,
  toNetworkProblemError,
} from "@/api/problem";

export interface ApiResult<T> {
  data?: T;
  error?: unknown;
  response: Response;
}

export interface VoidApiResult {
  error?: unknown;
  response: Response;
}

export function unwrap<T>(result: ApiResult<T>): T {
  if (result.response.ok && result.data !== undefined) {
    return result.data;
  }
  throw toApiProblemError(result.error ?? null, result.response);
}

export function unwrapVoid(result: VoidApiResult): void {
  if (!result.response.ok) {
    throw toApiProblemError(result.error ?? null, result.response);
  }
}

export function asProblem(error: unknown): ApiProblemError {
  return isApiProblemError(error) ? error : toNetworkProblemError();
}
