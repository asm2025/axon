import createClient from "openapi-fetch";
import type { paths } from "@/api/schema";

export type AxonApiClient = ReturnType<typeof createClient<paths>>;

export interface ApiClientOptions {
  baseUrl: string;
  getAccessToken: () => string | null;
  // The new token; null when the session is over; rejects when renewal could not be tried.
  renewSession: () => Promise<string | null>;
  onUnauthorized: () => void;
  fetch?: typeof fetch;
}

interface TrackedRequest {
  clone: Request;
  token: string;
}

export function createApiClient(options: ApiClientOptions): AxonApiClient {
  const fetchImpl: typeof fetch =
    options.fetch ?? ((input: RequestInfo | URL, init?: RequestInit) => fetch(input, init));
  const client = createClient<paths>({ baseUrl: options.baseUrl, fetch: fetchImpl });

  const tracked = new WeakMap<Request, TrackedRequest>();
  const retried = new WeakSet<Request>();
  let renewalInFlight: Promise<string | null> | null = null;

  function renewSessionOnce(): Promise<string | null> {
    if (renewalInFlight === null) {
      renewalInFlight = options.renewSession().finally(() => {
        renewalInFlight = null;
      });
    }
    return renewalInFlight;
  }

  client.use({
    onRequest({ request }) {
      const token = options.getAccessToken();
      if (token !== null && token.length > 0) {
        request.headers.set("Authorization", `Bearer ${token}`);
        tracked.set(request, { clone: request.clone(), token });
      }
      return request;
    },
    async onResponse({ request, response }) {
      if (response.status !== 401) {
        return response;
      }
      const entry = tracked.get(request);
      if (entry === undefined || retried.has(request)) {
        return response;
      }
      retried.add(request);

      const latest = options.getAccessToken();
      let nextToken: string | null;
      if (latest !== null && latest.length > 0 && latest !== entry.token) {
        nextToken = latest;
      } else {
        nextToken = await renewSessionOnce();
        if (nextToken === null) {
          options.onUnauthorized();
          return response;
        }
      }

      const retryRequest = entry.clone;
      retryRequest.headers.set("Authorization", `Bearer ${nextToken}`);
      const retryResponse = await fetchImpl(retryRequest);
      if (retryResponse.status === 401) {
        options.onUnauthorized();
      }
      return retryResponse;
    },
  });

  return client;
}
