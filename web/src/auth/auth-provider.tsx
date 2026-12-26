import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createApiClient } from "@/api/client";
import {
  ApiProblemError,
  isApiProblemError,
  isTransientProblem,
  toApiProblemError,
  toNetworkProblemError,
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
  const [bootPath] = useState(
    () =>
      initialPath ?? `${window.location.pathname}${window.location.search}${window.location.hash}`,
  );

  const [state, setState] = useState<AuthState>({ status: "bootstrapping" });
  const stateRef = useRef<AuthState>(state);
  const accessTokenRef = useRef<string | null>(null);
  const oidcUserRef = useRef<OidcUserLike | null>(null);
  const managerRef = useRef<OidcUserManagerLike | null>(null);
  const sessionActiveRef = useRef(false);
  // Sign-out increments this, so work started in an earlier session can tell that it is stale.
  const sessionRef = useRef(0);
  const renewalRef = useRef<Promise<OidcUserLike | null> | null>(null);
  const signOutRef = useRef<Promise<void> | null>(null);
  const bootRef = useRef<Promise<void> | null>(null);
  const callbackCacheRef = useRef<Map<string, Promise<CallbackResult>>>(new Map());

  useEffect(() => {
    stateRef.current = state;
  }, [state]);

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

  const clearSession = useCallback((): void => {
    accessTokenRef.current = null;
    oidcUserRef.current = null;
    sessionActiveRef.current = false;
    sessionRef.current += 1;
    queryClient.clear();
    safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
    if (mode === "api_key") {
      safeSessionRemove(API_KEY_STORAGE_KEY);
    }
  }, [mode, queryClient]);

  const discardTokens = useCallback(async (manager: OidcUserManagerLike): Promise<void> => {
    try {
      // A renewal in flight stores a rotated refresh token, which is then the one to revoke.
      await renewalRef.current;
    } catch {
      // A failed renewal leaves the stored user as it was.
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
  }, []);

  const performSignOut = useCallback(async (): Promise<void> => {
    const idToken = oidcUserRef.current?.id_token ?? undefined;
    clearSession();
    const manager = managerRef.current;
    if (mode === "api_key" || manager === null) {
      setState({ status: "unauthenticated", error: null });
      return;
    }
    // Sign-in stays out of reach until this ends, or its redirect would race the one below.
    setState({ status: "signing_out" });
    // Set before anything is awaited: a reload during revocation must not sign in again.
    safeSessionSet(OIDC_SIGNED_OUT_KEY, "1");
    await discardTokens(manager);
    try {
      await manager.signoutRedirect(idToken ? { id_token_hint: idToken } : {});
    } catch {
      // No end-session endpoint or a navigation failure: stay signed out without redirecting.
    }
    setState((current) =>
      current.status === "signing_out" ? { status: "unauthenticated", error: null } : current,
    );
  }, [clearSession, discardTokens, mode]);

  const beginSignOut = useCallback((): Promise<void> => {
    if (signOutRef.current === null) {
      signOutRef.current = performSignOut().finally(() => {
        signOutRef.current = null;
      });
    }
    return signOutRef.current;
  }, [performSignOut]);

  // The server ended the session, not the user. Going to the IdP's end-session endpoint would reload
  // the app and lose the page the user was on and the reason, so only the local session ends.
  const onUnauthorized = useCallback(
    (problem: ApiProblemError) => {
      if (!sessionActiveRef.current) {
        return;
      }
      clearSession();
      setState({ status: "unauthenticated", error: problem });
      if (managerRef.current !== null) {
        void discardTokens(managerRef.current);
      }
    },
    [clearSession, discardTokens],
  );

  const renewSession = useCallback(async (): Promise<string | null> => {
    if (mode !== "oidc") {
      return null;
    }
    const current = oidcUserRef.current;
    if (current === null || !current.refresh_token) {
      return null;
    }
    const manager = getManager();
    const session = sessionRef.current;
    try {
      renewalRef.current = manager.signinSilent();
      const renewed = await renewalRef.current;
      if (session !== sessionRef.current || renewed === null || !renewed.access_token) {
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
    } finally {
      renewalRef.current = null;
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

  const handleProfileFailure = useCallback((problem: ApiProblemError) => {
    if (problem.status === 403 && problem.code === "account_disabled") {
      setState({ status: "disabled", problem });
      return;
    }
    if (problem.status === 401) {
      setState({ status: "unauthenticated", error: problem });
      return;
    }
    setState({ status: "error", error: problem });
  }, []);

  const loadProfile = useCallback(async (): Promise<void> => {
    const session = sessionRef.current;
    // A pending or signed-in user keeps the page while the profile is refreshed.
    setState((current) =>
      current.status === "pending" || current.status === "authenticated"
        ? current
        : { status: "loading_profile" },
    );
    let problem: ApiProblemError;
    try {
      const { data, error, response } = await apiClient.GET("/api/v1/me");
      if (response.ok && data) {
        if (session === sessionRef.current) {
          applyMe(data);
        }
        return;
      }
      problem = toApiProblemError(error ?? null, response);
    } catch (caught) {
      problem = isApiProblemError(caught) ? caught : toNetworkProblemError();
    }
    if (session === sessionRef.current) {
      // A transient failure keeps the signed-in user on the page with the last known profile.
      if (isTransientProblem(problem) && stateRef.current.status === "authenticated") {
        return;
      }
      // A 401 has already ended the session through the client, which also reported why.
      handleProfileFailure(problem);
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
        setState({ status: "unauthenticated", error: null });
      }
      return;
    }

    if (isCallbackPath(bootPath)) {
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
      setState({ status: "unauthenticated", error: null });
      return;
    }
    if (safeSessionGet(OIDC_SILENT_ATTEMPT_KEY) !== null) {
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({ status: "unauthenticated", error: null });
      return;
    }

    safeSessionSet(OIDC_SILENT_ATTEMPT_KEY, "1");
    setState({ status: "redirecting" });
    try {
      await manager.signinRedirect({
        prompt: "none",
        state: { returnTo: sanitizeReturnTo(bootPath), silentAttempt: true },
      });
    } catch (error) {
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({ status: "unauthenticated", error: errorMessage(error) });
    }
  }, [bootPath, getManager, loadProfile, mode]);

  useEffect(() => {
    bootRef.current ??= boot();
  }, [boot]);

  useEffect(() => {
    // Back from the IdP can restore this page from the back/forward cache with its state intact,
    // so boot does not run again and the redirect would seem to be in progress forever.
    function handlePageShow(event: PageTransitionEvent): void {
      if (!event.persisted) {
        return;
      }
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState((current) =>
        current.status === "redirecting" || current.status === "signing_out"
          ? { status: "unauthenticated", error: null }
          : current,
      );
    }
    window.addEventListener("pageshow", handlePageShow);
    return () => window.removeEventListener("pageshow", handlePageShow);
  }, []);

  const completeOidcCallbackImpl = useCallback(
    async (url: string): Promise<CallbackResult> => {
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      try {
        const completed = await getManager().signinRedirectCallback(url);
        const redirectState = readRedirectState(completed.state);
        if (!completed.access_token) {
          setState({ status: "unauthenticated", error: "sign_in_failed" });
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
        const record = asRecord(error);
        const redirectState = readRedirectState(record?.state);
        // Having no IdP session is the normal answer to the silent attempt, not a failure to show.
        const silentFailure = redirectState.silentAttempt === true && isSilentLoginError(error);
        const message = silentFailure
          ? null
          : typeof record?.error === "string"
            ? record.error
            : errorMessage(error);
        setState({ status: "unauthenticated", error: message });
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
      const target = sanitizeReturnTo(returnTo);
      safeSessionRemove(OIDC_SIGNED_OUT_KEY);
      safeSessionRemove(OIDC_SILENT_ATTEMPT_KEY);
      setState({ status: "redirecting" });
      try {
        const manager = getManager();
        await manager.signinRedirect({ state: { returnTo: target } });
      } catch (error) {
        setState({ status: "unauthenticated", error: errorMessage(error) });
      }
    },
    [getManager],
  );

  const signInApiKey = useCallback(
    async (input: string): Promise<ApiProblemError | null> => {
      const key = input.trim();
      // fetch refuses to build a header from other characters, which would look like a network error.
      if (!/^[\x20-\x7e]+$/.test(key)) {
        return new ApiProblemError({
          status: 401,
          code: "unauthenticated",
          title: "The key is not valid.",
          requestId: null,
          detail: null,
          teams: null,
          retryAfterSeconds: null,
        });
      }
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
        setState({ status: "unauthenticated", error: null });
        return problem;
      } catch (caught) {
        accessTokenRef.current = previousToken;
        sessionActiveRef.current = previousActive;
        const problem = isApiProblemError(caught) ? caught : toNetworkProblemError();
        setState({ status: "unauthenticated", error: null });
        return problem;
      }
    },
    [apiClient, applyMe],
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
