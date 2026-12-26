import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { components } from "@/api/schema";
import { useInviteRedemption } from "@/components/teams/use-invite-redemption";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { formatDateTime } from "@/lib/format";
import { extractInviteCode } from "@/lib/invite";

type TeamMembership = components["schemas"]["TeamMembership"];

export function RedeemInviteDialog({
  open,
  onOpenChange,
  onJoined,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onJoined: (membership: TeamMembership) => void | Promise<void>;
}): React.JSX.Element {
  const { t } = useTranslation();
  const { phase, preview, problem, inspect, join, reset } = useInviteRedemption();
  const [raw, setRaw] = useState("");
  const [inputError, setInputError] = useState<string | null>(null);

  function handleOpenChange(next: boolean): void {
    if (!next && phase === "joining") {
      return;
    }
    if (!next) {
      reset();
      setRaw("");
      setInputError(null);
    }
    onOpenChange(next);
  }

  function handleSubmit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    const code = extractInviteCode(raw);
    if (code.length === 0) {
      setInputError(t("invite.code_error"));
      return;
    }
    setInputError(null);
    void inspect(code);
  }

  async function handleJoin(): Promise<void> {
    const joined = await join();
    if (joined === null) {
      return;
    }
    handleOpenChange(false);
    await onJoined(joined);
  }

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent dismissible={phase !== "joining"}>
        {preview !== null ? (
          <div className="flex flex-col gap-4">
            <DialogHeader>
              <DialogTitle>{t("invite.confirm_title")}</DialogTitle>
              <DialogDescription>
                {t("invite.expires", { date: formatDateTime(preview.expires_at) })}
              </DialogDescription>
            </DialogHeader>
            <p className="heading-2 text-ink wrap-anywhere">{preview.team_name}</p>
            {problem !== null ? (
              <ProblemAlert
                code={problem.code}
                detail={problem.detail}
                requestId={problem.requestId}
              />
            ) : null}
            <DialogFooter>
              <Button
                variant="secondary"
                disabled={phase === "joining"}
                onClick={() => handleOpenChange(false)}
              >
                {t("invite.cancel")}
              </Button>
              <Button disabled={phase === "joining"} onClick={() => void handleJoin()}>
                {phase === "joining" ? t("invite.joining") : t("invite.join")}
              </Button>
            </DialogFooter>
          </div>
        ) : (
          <form onSubmit={handleSubmit}>
            <DialogHeader>
              <DialogTitle>{t("invite.title")}</DialogTitle>
              <DialogDescription>{t("invite.dialog_description")}</DialogDescription>
            </DialogHeader>
            <div className="flex flex-col gap-4">
              <Field
                label={t("invite.code_label")}
                htmlFor="redeem-invite-code"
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
              {problem !== null ? (
                <ProblemAlert
                  code={problem.code}
                  detail={problem.detail}
                  requestId={problem.requestId}
                />
              ) : null}
            </div>
            <DialogFooter>
              <Button variant="secondary" onClick={() => handleOpenChange(false)}>
                {t("invite.cancel")}
              </Button>
              <Button type="submit" disabled={phase === "inspecting"}>
                {phase === "inspecting" ? t("invite.checking") : t("invite.check")}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
