import { Lock } from "lucide-react";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { Navigate, useLocation } from "react-router";
import { isApiProblemError, type ApiProblemError } from "@/api/problem";
import { useAuth } from "@/auth/auth-context";
import { readRedirectState } from "@/auth/oidc";
import { AxonLockup } from "@/components/brand/axon-logo";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusLayout } from "@/components/shell/status-layout";
import { StatusError, StatusLoading } from "@/components/shell/status-views";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/input";
import { isInvitePath } from "@/lib/invite";

const KEY_PROBLEM_ID = "api-key-problem";

export function SignInPage(): React.JSX.Element {
  const { bootstrap, state, signInOidc, signInApiKey } = useAuth();
  const { t } = useTranslation();
  const { returnTo } = readRedirectState(useLocation().state);
  const [key, setKey] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [keyProblem, setKeyProblem] = useState<ApiProblemError | null>(null);
  const mode = bootstrap.auth.mode;

  if (state.status === "authenticated") {
    return <Navigate to={returnTo} replace />;
  }
  if (state.status === "pending") {
    return <Navigate to={isInvitePath(returnTo) ? returnTo : "/pending"} replace />;
  }
  if (state.status === "disabled") {
    return <Navigate to="/disabled" replace />;
  }
  if (state.status === "bootstrapping" || state.status === "loading_profile") {
    return <StatusLoading labelKey="auth.checking_session" />;
  }
  if (state.status === "redirecting") {
    return <StatusLoading labelKey="auth.signing_in" />;
  }
  if (state.status === "signing_out") {
    return <StatusLoading labelKey="auth.signing_out" />;
  }
  if (state.status === "error") {
    return <StatusError error={state.error} />;
  }

  const sessionProblem =
    isApiProblemError(state.error) && keyProblem === null && !submitting ? state.error : null;

  async function handleApiKeySubmit(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    setSubmitting(true);
    setKeyProblem(null);
    const problem = await signInApiKey(key);
    setSubmitting(false);
    if (problem !== null) {
      setKeyProblem(problem);
    }
  }

  return (
    <StatusLayout env={bootstrap.runtime.env} logo={false}>
      <div className="flex flex-col gap-[var(--space-5)]">
        <div className="flex flex-col items-center gap-3 text-center">
          <h1 aria-label={t("auth.sign_in_title")}>
            <AxonLockup className="h-14" />
          </h1>
          {mode === "oidc" ? (
            <p className="text-ink-muted body">{t("auth.sign_in_oidc_body")}</p>
          ) : null}
        </div>

        {typeof state.error === "string" ? (
          <p role="alert" className="text-danger caption flex items-center gap-1">
            <span aria-hidden="true">✕</span>
            <span>{t("auth.callback_failed")}</span>
          </p>
        ) : null}

        {sessionProblem !== null ? (
          <ProblemAlert
            code={sessionProblem.code}
            detail={sessionProblem.detail}
            requestId={sessionProblem.requestId}
          />
        ) : null}

        {mode === "oidc" ? (
          <Button className="w-full" onClick={() => void signInOidc(returnTo)}>
            {t("auth.sign_in_button")}
          </Button>
        ) : (
          <form
            className="flex flex-col gap-4"
            onSubmit={(event) => void handleApiKeySubmit(event)}
          >
            <Field
              label={t("auth.api_key_label")}
              htmlFor="api-key"
              type="password"
              mono
              autoComplete="off"
              placeholder={t("auth.api_key_placeholder")}
              help={t("auth.api_key_help")}
              leadingIcon={<Lock size={16} strokeWidth={1.5} aria-hidden="true" />}
              invalid={keyProblem !== null}
              aria-describedby={keyProblem !== null ? KEY_PROBLEM_ID : undefined}
              value={key}
              onChange={(event) => setKey(event.target.value)}
            />
            {keyProblem !== null ? (
              <ProblemAlert
                id={KEY_PROBLEM_ID}
                code={keyProblem.code}
                title={
                  keyProblem.code === "unauthenticated" ? t("errors.wrong_api_key") : undefined
                }
                detail={keyProblem.detail}
                requestId={keyProblem.requestId}
              />
            ) : null}
            <Button type="submit" className="w-full" disabled={submitting}>
              {submitting ? t("auth.signing_in") : t("auth.sign_in_button")}
            </Button>
          </form>
        )}
      </div>
    </StatusLayout>
  );
}
