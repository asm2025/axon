import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createApiClient } from "@/api/client";
import {
  isApiProblemError,
  toApiProblemError,
  toNetworkProblemError,
  type ApiProblemError,
} from "@/api/problem";
import type { components } from "@/api/schema";
import {
  createOidcUserManager,
  isRefreshRefused,
  isSilentLoginError,
  readRedirectState,
  type OidcUserLike,
  type OidcUserManagerLike,
} from "@/auth/oidc";
import {
  API_KEY_STORAGE_KEY,
  OIDC_SIGNED_OUT_KEY,
  OIDC_SILENT_ATTEMPT_KEY,
  safeSessionGet,
  safeSessionRemove,
  safeSessionSet,
  sanitizeReturnTo,
} from "@/auth/storage";
import { AuthContext, type AuthContextValue, type AuthState } from "@/auth/auth-context";
import type { AuthConfig, BootstrapConfig } from "@/config/runtime";

type Me = components["schemas"]["Me"];

interface CallbackResult {
  ok: boolean;
  returnTo: string;
  silentFailure: boolean;
  error: string | null;
}

function isCallbackPath(path: string): boolean {
  return (path.split(/[?#]/)[0] ?? "") === "/auth/callback";
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value === "object" && value !== null) {
    return value as Record<string, unknown>;
  }
  return null;
}

function errorMessage(error: unknown): string {
  if (error instanceof Error && error.message.length > 0) {
    return error.message;
  }
  if (typeof error === "string" && error.length > 0) {
    return error;
  }
  return "sign_in_failed";
}

export function AuthProvider({
  bootstrap,
  userManagerFactory,
  fetch: fetchOption,
  initialPath,
  children,
}: {
  bootstrap: BootstrapConfig;
  userManagerFactory?: (oidcConfig: NonNullable<AuthConfig["oidc"]>) => OidcUserManagerLike;
  fetch?: typeof fetch;
  initialPath?: string;
  children: ReactNode;
}): React.JSX.Element {
  const queryClient = useQueryClient();
  const mode = bootstrap.auth.mode;
  const rawInitialPath =
    initialPath ?? `${window.location.pathname}${window.location.search}${window.location.hash}`;
  const resolvedInitialPath = sanitizeReturnTo(rawInitialPath);

  const [state, setState] = useState<AuthState>({ status: "bootstrapping" });
  const accessTokenRef = useRef<string | null>(null);
  const oidcUserRef = useRef<OidcUserLike | null>(null);
  const managerRef = useRef<OidcUserManagerLike | null>(null);
  const sessionActiveRef = useRef(false);
  const signOutRef = useRef<Promise<void> | null>(null);
  const bootRef = useRef<Promise<void> | null>(null);
  const callbackCacheRef = useRef<Map<string, Promise<CallbackResult>>>(new Map());

  const applyMe = useCallback((me: Me) => {
    if (me.user.status === "pending") {
      setState({ status: "pending", me });
    } else if (me.user.status === "disabled") {
      setState({ status: "disabled", problem: null });
    } else {
      setState({ status: "authenticated", me });
    }
  }, []);

  const getManager = useCallback((): OidcUserManagerLike => {
    if (managerRef.current === null) {
      const oidcConfig = bootstrap.auth.oidc;
      if (oidcConfig === undefined || oidcConfig === null) {
        throw new Error("The server's auth config has no OIDC settings.");
      }
      managerRef.current = userManagerFactory
        ? userManagerFactory(oidcConfig)
        : createOidcUserManager(oidcConfig);
    }
    return managerRef.current;
  }, [bootstrap.auth.oidc, userManagerFactory]);

  const performSignOut = useCallback(async (): Promise<void> => {
    const user = oidcUserRef.current;
    const idToken = user?.id_token ?? undefined;
    accessTokenRef.current = null;
    oidcUserRef.current = null;
    sessionActiveRef.current = false;
    queryClient.clear();
    safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
    setState({ status: "unauthenticated", error: null, returnTo: resolvedInitialPath });

    if (mode === "api_key") {
      safeSessionRemove(API_KEY_STORAGE_KEY);
      return;
    }
    const manager = managerRef.current;
    if (manager === null) {
      return;
    }
    try {
      await manager.revokeTokens(["refresh_token"]);
    } catch {
      // Revocation is best effort; the local session is cleared either way.
    }
    try {
      await manager.removeUser();
    } catch {
      // Removing the stored user is best effort too.
    }
    safeSessionSet(OIDC_SIGNED_OUT_KEY, "1");
    try {
      await manager.signoutRedirect(idToken ? { id_token_hint: idToken } : {});
    } catch {
      // No end-session endpoint or a navigation failure: stay signed out without redirecting.
    }
  }, [mode, queryClient, resolvedInitialPath]);

  const beginSignOut = useCallback((): Promise<void> => {
    if (signOutRef.current === null) {
      signOutRef.current = performSignOut().finally(() => {
        signOutRef.current = null;
      });
    }
    return signOutRef.current;
  }, [performSignOut]);

  const onUnauthorized = useCallback(() => {
    if (!sessionActiveRef.current) {
      return;
    }
    void beginSignOut();
  }, [beginSignOut]);

  const renewSession = useCallback(async (): Promise<string | null> => {
    if (mode !== "oidc") {
      return null;
    }
    const current = oidcUserRef.current;
    if (current === null || !current.refresh_token) {
      return null;
    }
    const manager = getManager();
    try {
      const renewed = await manager.signinSilent();
      if (renewed === null || !renewed.access_token) {
        return null;
      }
      const merged: OidcUserLike = {
        ...current,
        ...renewed,
        access_token: renewed.access_token,
        refresh_token: renewed.refresh_token ?? current.refresh_token,
        id_token: renewed.id_token ?? current.id_token,
      };
      oidcUserRef.current = merged;
      accessTokenRef.current = merged.access_token;
      sessionActiveRef.current = true;
      return merged.access_token;
    } catch (error) {
      if (isRefreshRefused(error)) {
        return null;
      }
      throw toNetworkProblemError();
    }
  }, [getManager, mode]);

  const getAccessToken = useCallback(() => accessTokenRef.current, []);

  const apiClient = useMemo(
    () =>
      // createApiClient only stores these callbacks; none of them runs during render.
      // eslint-disable-next-line react-hooks/refs
      createApiClient({
        baseUrl: bootstrap.runtime.apiBaseUrl,
        getAccessToken,
        renewSession,
        onUnauthorized,
        fetch: fetchOption,
      }),
    [bootstrap.runtime.apiBaseUrl, fetchOption, getAccessToken, renewSession, onUnauthorized],
  );

  const handleProfileFailure = useCallback(
    (problem: ApiProblemError) => {
      if (problem.status === 403 && problem.code === "account_disabled") {
        setState({ status: "disabled", problem });
        return;
      }
      if (problem.status === 401) {
        if (mode === "api_key") {
          safeSessionRemove(API_KEY_STORAGE_KEY);
          accessTokenRef.current = null;
          sessionActiveRef.current = false;
        }
        setState({ status: "unauthenticated", error: problem, returnTo: resolvedInitialPath });
        return;
      }
      setState({ status: "error", error: problem });
    },
    [mode, resolvedInitialPath],
  );

  const loadProfile = useCallback(async (): Promise<void> => {
    setState({ status: "loading_profile" });
    try {
      const { data, error, response } = await apiClient.GET("/api/v1/me");
      if (response.ok && data) {
        applyMe(data);
        return;
      }
      handleProfileFailure(toApiProblemError(error ?? null, response));
    } catch (caught) {
      handleProfileFailure(isApiProblemError(caught) ? caught : toNetworkProblemError());
    }
  }, [apiClient, applyMe, handleProfileFailure]);

  const boot = useCallback(async (): Promise<void> => {
    if (mode === "api_key") {
      const stored = safeSessionGet(API_KEY_STORAGE_KEY);
      if (stored !== null && stored.length > 0) {
        accessTokenRef.current = stored;
        sessionActiveRef.current = true;
        await loadProfile();
      } else {
        setState({ status: "unauthenticated", error: null, returnTo: resolvedInitialPath });
      }
      return;
    }

    if (isCallbackPath(rawInitialPath)) {
      return;
    }

    const manager = getManager();
    let existing: OidcUserLike | null;
    try {
      existing = await manager.getUser();
    } catch {
      existing = null;
    }
    if (existing !== null && existing.access_token.length > 0 && !existing.expired) {
      oidcUserRef.current = existing;
      accessTokenRef.current = existing.access_token;
      sessionActiveRef.current = true;
      await loadProfile();
      return;
    }

    if (safeSessionGet(OIDC_SIGNED_OUT_KEY) !== null) {
      safeSessionRemove(OIDC_SIGNED_OUT_KEY);
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({ status: "unauthenticated", error: null, returnTo: resolvedInitialPath });
      return;
    }
    if (safeSessionGet(OIDC_SILENT_ATTEMPT_KEY) !== null) {
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({ status: "unauthenticated", error: null, returnTo: resolvedInitialPath });
      return;
    }

    safeSessionSet(OIDC_SILENT_ATTEMPT_KEY, "1");
    setState({ status: "redirecting" });
    try {
      await manager.signinRedirect({
        prompt: "none",
        state: { returnTo: resolvedInitialPath, silentAttempt: true },
      });
    } catch (error) {
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({
        status: "unauthenticated",
        error: errorMessage(error),
        returnTo: resolvedInitialPath,
      });
    }
  }, [getManager, loadProfile, mode, rawInitialPath, resolvedInitialPath]);

  useEffect(() => {
    bootRef.current ??= boot();
  }, [boot]);

  const completeOidcCallbackImpl = useCallback(
    async (url: string): Promise<CallbackResult> => {
      const manager = getManager();
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      try {
        const completed = await manager.signinRedirectCallback(url);
        safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
        const redirectState = readRedirectState(completed.state);
        if (!completed.access_token) {
          setState({
            status: "unauthenticated",
            error: "sign_in_failed",
            returnTo: redirectState.returnTo,
          });
          return {
            ok: false,
            returnTo: redirectState.returnTo,
            silentFailure: false,
            error: "sign_in_failed",
          };
        }
        oidcUserRef.current = completed;
        accessTokenRef.current = completed.access_token;
        sessionActiveRef.current = true;
        await loadProfile();
        return {
          ok: true,
          returnTo: redirectState.returnTo,
          silentFailure: false,
          error: null,
        };
      } catch (error) {
        safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
        const record = asRecord(error);
        const redirectState = readRedirectState(record?.state);
        const message = typeof record?.error === "string" ? record.error : errorMessage(error);
        const silentFailure = isSilentLoginError(error);
        setState({
          status: "unauthenticated",
          error: message,
          returnTo: redirectState.returnTo,
        });
        return {
          ok: false,
          returnTo: redirectState.returnTo,
          silentFailure,
          error: message,
        };
      }
    },
    [getManager, loadProfile],
  );

  const completeOidcCallback = useCallback(
    (url: string): Promise<CallbackResult> => {
      const cache = callbackCacheRef.current;
      const cached = cache.get(url);
      if (cached !== undefined) {
        return cached;
      }
      const pending = completeOidcCallbackImpl(url);
      cache.set(url, pending);
      return pending;
    },
    [completeOidcCallbackImpl],
  );

  const signInOidc = useCallback(
    async (returnTo?: string): Promise<void> => {
      const target = sanitizeReturnTo(returnTo ?? resolvedInitialPath);
      safeSessionRemove(OIDC_SIGNED_OUT_KEY);
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({ status: "redirecting" });
      try {
        const manager = getManager();
        await manager.signinRedirect({ state: { returnTo: target } });
      } catch (error) {
        setState({
          status: "unauthenticated",
          error: errorMessage(error),
          returnTo: target,
        });
      }
    },
    [getManager, resolvedInitialPath],
  );

  const signInApiKey = useCallback(
    async (key: string): Promise<ApiProblemError | null> => {
      const previousToken = accessTokenRef.current;
      const previousActive = sessionActiveRef.current;
      accessTokenRef.current = key;
      sessionActiveRef.current = false;
      try {
        const { data, error, response } = await apiClient.GET("/api/v1/me");
        if (response.ok && data) {
          safeSessionSet(API_KEY_STORAGE_KEY, key);
          sessionActiveRef.current = true;
          applyMe(data);
          return null;
        }
        const problem = toApiProblemError(error ?? null, response);
        accessTokenRef.current = previousToken;
        sessionActiveRef.current = previousActive;
        setState({ status: "unauthenticated", error: null, returnTo: resolvedInitialPath });
        return problem;
      } catch (caught) {
        accessTokenRef.current = previousToken;
        sessionActiveRef.current = previousActive;
        const problem = isApiProblemError(caught) ? caught : toNetworkProblemError();
        setState({ status: "unauthenticated", error: null, returnTo: resolvedInitialPath });
        return problem;
      }
    },
    [apiClient, applyMe, resolvedInitialPath],
  );

  const value = useMemo<AuthContextValue>(
    () => ({
      bootstrap,
      state,
      apiClient,
      signInOidc,
      signInApiKey,
      completeOidcCallback,
      signOut: beginSignOut,
      refreshMe: loadProfile,
    }),
    [
      bootstrap,
      state,
      apiClient,
      signInOidc,
      signInApiKey,
      completeOidcCallback,
      beginSignOut,
      loadProfile,
    ],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}
