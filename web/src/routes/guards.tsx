import type { ReactNode } from "react";
import { Navigate, Outlet, useLocation } from "react-router";
import { useAuth } from "@/auth/auth-context";
import { StatusError, StatusLoading } from "@/components/shell/status-views";

export function RequireActive({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  const { pathname, search, hash } = useLocation();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <StatusLoading labelKey="auth.checking_session" />;
    case "redirecting":
      return <StatusLoading labelKey="auth.signing_in" />;
    case "signing_out":
      return <StatusLoading labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace state={{ returnTo: `${pathname}${search}${hash}` }} />;
    case "pending":
      return <Navigate to="/pending" replace />;
    case "disabled":
      return <Navigate to="/disabled" replace />;
    case "error":
      return <StatusError error={state.error} />;
    case "authenticated":
      return <>{children ?? <Outlet />}</>;
  }
}

export function RequirePending({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <StatusLoading labelKey="auth.checking_session" />;
    case "redirecting":
      return <StatusLoading labelKey="auth.signing_in" />;
    case "signing_out":
      return <StatusLoading labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace />;
    case "authenticated":
      return <Navigate to="/" replace />;
    case "disabled":
      return <Navigate to="/disabled" replace />;
    case "error":
      return <StatusError error={state.error} />;
    case "pending":
      return <>{children ?? <Outlet />}</>;
  }
}

export function RequireDisabled({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <StatusLoading labelKey="auth.checking_session" />;
    case "redirecting":
      return <StatusLoading labelKey="auth.signing_in" />;
    case "signing_out":
      return <StatusLoading labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace />;
    case "authenticated":
      return <Navigate to="/" replace />;
    case "pending":
      return <Navigate to="/pending" replace />;
    case "error":
      return <StatusError error={state.error} />;
    case "disabled":
      return <>{children ?? <Outlet />}</>;
  }
}

export function RequireSignedIn({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  const { pathname, search, hash } = useLocation();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <StatusLoading labelKey="auth.checking_session" />;
    case "redirecting":
      return <StatusLoading labelKey="auth.signing_in" />;
    case "signing_out":
      return <StatusLoading labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace state={{ returnTo: `${pathname}${search}${hash}` }} />;
    case "disabled":
      return <Navigate to="/disabled" replace />;
    case "error":
      return <StatusError error={state.error} />;
    case "authenticated":
    case "pending":
      return <>{children ?? <Outlet />}</>;
  }
}

export function RequireAdmin({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  if (state.status === "authenticated" && state.me.user.role === "admin") {
    return <>{children ?? <Outlet />}</>;
  }
  return <Navigate to="/" replace />;
}
