import { createContext, useContext, type Context } from "react";
import type { AxonApiClient } from "@/api/client";
import type { ApiProblemError } from "@/api/problem";
import type { components } from "@/api/schema";
import type { BootstrapConfig } from "@/config/runtime";

type Me = components["schemas"]["Me"];

export type AuthState =
  | { status: "bootstrapping" }
  | { status: "redirecting" }
  | {
      status: "unauthenticated";
      error: ApiProblemError | string | null;
      returnTo: string;
    }
  | { status: "loading_profile" }
  | { status: "authenticated"; me: Me }
  | { status: "pending"; me: Me }
  | { status: "disabled"; problem: ApiProblemError | null }
  | { status: "error"; error: ApiProblemError };

export interface AuthContextValue {
  bootstrap: BootstrapConfig;
  state: AuthState;
  apiClient: AxonApiClient;
  signInOidc: (returnTo?: string) => Promise<void>;
  signInApiKey: (key: string) => Promise<ApiProblemError | null>;
  completeOidcCallback: (url: string) => Promise<{
    ok: boolean;
    returnTo: string;
    silentFailure: boolean;
    error: string | null;
  }>;
  signOut: () => Promise<void>;
  refreshMe: () => Promise<void>;
}

export const AuthContext: Context<AuthContextValue | null> = createContext<AuthContextValue | null>(
  null,
);

export function useAuth(): AuthContextValue {
  const value = useContext(AuthContext);
  if (value === null) {
    throw new Error("useAuth must be used inside an AuthProvider.");
  }
  return value;
}
