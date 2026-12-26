import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Navigate, Outlet, useLocation } from "react-router";
import type { ApiProblemError } from "@/api/problem";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusLayout } from "@/components/shell/status-layout";
import { Button } from "@/components/ui/button";

function LoadingView({ labelKey }: { labelKey: string }): React.JSX.Element {
  const { bootstrap } = useAuth();
  const { t } = useTranslation();
  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <p className="text-ink-muted text-[14px] leading-[22px]">{t(labelKey)}</p>
    </StatusLayout>
  );
}

function ErrorView({ error }: { error: ApiProblemError }): React.JSX.Element {
  const { bootstrap, refreshMe } = useAuth();
  const { t } = useTranslation();
  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <div className="flex flex-col gap-4">
        <ProblemAlert code={error.code} detail={error.detail} requestId={error.requestId} />
        <div>
          <Button onClick={() => void refreshMe()}>{t("common.retry")}</Button>
        </div>
      </div>
    </StatusLayout>
  );
}

export function RequireActive({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  const { pathname, search, hash } = useLocation();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <LoadingView labelKey="auth.checking_session" />;
    case "redirecting":
      return <LoadingView labelKey="auth.signing_in" />;
    case "signing_out":
      return <LoadingView labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace state={{ returnTo: `${pathname}${search}${hash}` }} />;
    case "pending":
      return <Navigate to="/pending" replace />;
    case "disabled":
      return <Navigate to="/disabled" replace />;
    case "error":
      return <ErrorView error={state.error} />;
    case "authenticated":
      return <>{children ?? <Outlet />}</>;
  }
}

export function RequirePending({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <LoadingView labelKey="auth.checking_session" />;
    case "redirecting":
      return <LoadingView labelKey="auth.signing_in" />;
    case "signing_out":
      return <LoadingView labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace />;
    case "authenticated":
      return <Navigate to="/" replace />;
    case "disabled":
      return <Navigate to="/disabled" replace />;
    case "error":
      return <ErrorView error={state.error} />;
    case "pending":
      return <>{children ?? <Outlet />}</>;
  }
}

export function RequireDisabled({ children }: { children?: ReactNode }): React.JSX.Element {
  const { state } = useAuth();
  switch (state.status) {
    case "bootstrapping":
    case "loading_profile":
      return <LoadingView labelKey="auth.checking_session" />;
    case "redirecting":
      return <LoadingView labelKey="auth.signing_in" />;
    case "signing_out":
      return <LoadingView labelKey="auth.signing_out" />;
    case "unauthenticated":
      return <Navigate to="/sign-in" replace />;
    case "authenticated":
      return <Navigate to="/" replace />;
    case "pending":
      return <Navigate to="/pending" replace />;
    case "error":
      return <ErrorView error={state.error} />;
    case "disabled":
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
