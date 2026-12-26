import { QueryClient } from "@tanstack/react-query";
import { isApiProblemError, isTransientProblem } from "@/api/problem";

export function shouldRetryQuery(failureCount: number, error: unknown): boolean {
  if (failureCount >= 3) {
    return false;
  }
  if (isApiProblemError(error)) {
    if (error.status === 429) {
      return false;
    }
    return isTransientProblem(error);
  }
  // A fetch rejection (offline) is a TypeError; retry it like a network problem.
  return true;
}

export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: shouldRetryQuery,
      },
    },
  });
}
