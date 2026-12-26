import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { Link, useLocation, useNavigate } from "react-router";
import type { ApiProblemError } from "@/api/problem";
import { queryKeys } from "@/api/query-keys";
import type { components } from "@/api/schema";
import { useAuth } from "@/auth/auth-context";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { StatusLayout } from "@/components/shell/status-layout";
import {
  useInviteRedemption,
  type InviteRedemption,
} from "@/components/teams/use-invite-redemption";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/input";
import { formatDateTime } from "@/lib/format";
import { buildAppInviteDeepLink, extractInviteCode } from "@/lib/invite";
import { useIsMounted } from "@/lib/use-is-mounted";

type InvitePreview = components["schemas"]["InvitePreview"];

function InviteConfirm({
  preview,
  problem,
  joining,
  code,
  cancelTo,
  onJoin,
}: {
  preview: InvitePreview;
  problem: ApiProblemError | null;
  joining: boolean;
  code: string;
  cancelTo: string;
  onJoin: () => Promise<void>;
}): React.JSX.Element {
  const { bootstrap } = useAuth();
  const { t } = useTranslation();
  return (
    <div className="border-line bg-surface flex flex-col gap-4 rounded-[var(--radius-md)] border p-4">
      <div className="flex flex-col gap-1">
        <p className="eyebrow text-ink-faint">{t("invite.team_label")}</p>
        <p className="heading-2 text-ink wrap-anywhere">{preview.team_name}</p>
        <p className="caption text-ink-muted">
          {t("invite.expires", { date: formatDateTime(preview.expires_at) })}
        </p>
      </div>
      {problem !== null ? (
        <ProblemAlert code={problem.code} detail={problem.detail} requestId={problem.requestId} />
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button disabled={joining} onClick={() => void onJoin()}>
          {joining ? t("invite.joining") : t("invite.join")}
        </Button>
        {joining ? (
          <>
            <Button variant="secondary" disabled>
              {t("invite.open_in_app")}
            </Button>
            <Button variant="ghost" disabled>
              {t("invite.cancel")}
            </Button>
          </>
        ) : (
          <>
            <Button variant="secondary" asChild>
              <a href={buildAppInviteDeepLink(bootstrap.runtime.env, code)}>
                {t("invite.open_in_app")}
              </a>
            </Button>
            <Button variant="ghost" asChild>
              <Link to={cancelTo}>{t("invite.cancel")}</Link>
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

function useInviteJoinAction(): {
  handleJoin: (flow: InviteRedemption) => Promise<void>;
  cancelTo: string;
} {
  const { state, refreshMe } = useAuth();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const isMounted = useIsMounted();
  const cancelTo = state.status === "pending" ? "/pending" : "/";

  async function handleJoin(flow: InviteRedemption): Promise<void> {
    const joined = await flow.join();
    if (joined === null) {
      return;
    }
    if (isMounted()) {
      const target = cancelTo === "/pending" ? "/pending" : `/teams/${joined.team.id}`;
      void navigate(target, { replace: true });
    }
    void queryClient.invalidateQueries({ queryKey: queryKeys.teams });
    void refreshMe();
  }

  return { handleJoin, cancelTo };
}

function InviteCodeFlow({ code }: { code: string }): React.JSX.Element {
  const { t } = useTranslation();
  const flow = useInviteRedemption();
  const { handleJoin, cancelTo } = useInviteJoinAction();
  const { inspect } = flow;

  useEffect(() => {
    void inspect(code);
  }, [code, inspect]);

  if (flow.preview !== null) {
    return (
      <InviteConfirm
        preview={flow.preview}
        problem={flow.problem}
        joining={flow.phase === "joining"}
        code={code}
        cancelTo={cancelTo}
        onJoin={() => handleJoin(flow)}
      />
    );
  }
  if (flow.problem !== null) {
    return (
      <div className="flex flex-col gap-3">
        <ProblemAlert
          code={flow.problem.code}
          detail={flow.problem.detail}
          requestId={flow.problem.requestId}
        />
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" onClick={() => void inspect(code)}>
            {t("common.retry")}
          </Button>
          <Button variant="ghost" asChild>
            <Link to={cancelTo}>{t("invite.cancel")}</Link>
          </Button>
        </div>
      </div>
    );
  }
  return (
    <p role="status" className="body text-ink-muted">
      {t("invite.checking_invite")}
    </p>
  );
}

function InvitePasteFlow(): React.JSX.Element {
  const { t } = useTranslation();
  const flow = useInviteRedemption();
  const { handleJoin, cancelTo } = useInviteJoinAction();
  const [raw, setRaw] = useState("");
  const [submittedCode, setSubmittedCode] = useState("");
  const [inputError, setInputError] = useState<string | null>(null);

  function handleSubmit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    const code = extractInviteCode(raw);
    if (code.length === 0) {
      setInputError(t("invite.code_error"));
      return;
    }
    setInputError(null);
    setSubmittedCode(code);
    void flow.inspect(code);
  }

  if (flow.preview !== null) {
    return (
      <InviteConfirm
        preview={flow.preview}
        problem={flow.problem}
        joining={flow.phase === "joining"}
        code={submittedCode}
        cancelTo={cancelTo}
        onJoin={() => handleJoin(flow)}
      />
    );
  }

  return (
    <form
      onSubmit={handleSubmit}
      className="border-line bg-surface flex flex-col gap-4 rounded-[var(--radius-md)] border p-4"
    >
      <Field
        label={t("invite.code_label")}
        htmlFor="invite-paste-code"
        mono
        placeholder={t("invite.code_placeholder")}
        help={t("invite.code_help")}
        error={inputError}
        value={raw}
        onChange={(event) => {
          setRaw(event.target.value);
          setInputError(null);
        }}
        autoComplete="off"
      />
      {flow.problem !== null ? (
        <ProblemAlert
          code={flow.problem.code}
          detail={flow.problem.detail}
          requestId={flow.problem.requestId}
        />
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" disabled={flow.phase === "inspecting"}>
          {flow.phase === "inspecting" ? t("invite.checking") : t("invite.check")}
        </Button>
        <Button variant="ghost" asChild>
          <Link to={cancelTo}>{t("invite.cancel")}</Link>
        </Button>
      </div>
    </form>
  );
}

export function InvitePage(): React.JSX.Element | null {
  const { bootstrap, state } = useAuth();
  const { t } = useTranslation();
  const location = useLocation();

  if (state.status !== "authenticated" && state.status !== "pending") {
    return null;
  }
  const code = extractInviteCode(location.hash);

  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <div className="flex flex-col gap-[var(--space-5)]">
        <div className="flex flex-col gap-1">
          <h1 className="heading-1 text-ink">{t("invite.title")}</h1>
          <p className="body text-ink-muted">{t("invite.description")}</p>
        </div>
        {code.length > 0 ? <InviteCodeFlow key={code} code={code} /> : <InvitePasteFlow />}
      </div>
    </StatusLayout>
  );
}
