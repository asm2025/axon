import { AlertDialog as RadixAlertDialog } from "radix-ui";
import { useId, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { ApiProblemError } from "@/api/problem";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/input";
import { useReturnFocus } from "@/components/ui/use-return-focus";
import { cn } from "@/lib/utils";

export interface ConfirmDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: string;
  confirmLabel: string;
  pendingLabel: string;
  variant?: "danger" | "primary" | "secondary";
  confirmValue?: string;
  confirmInputLabel?: string;
  confirmInputPlaceholder?: string;
  pending?: boolean;
  error?: ApiProblemError | null;
  errorExtra?: ReactNode;
  onConfirm: () => void | Promise<void>;
}

export function ConfirmDialog(props: ConfirmDialogProps): React.JSX.Element {
  return (
    <RadixAlertDialog.Root open={props.open} onOpenChange={props.onOpenChange}>
      {props.open ? <ConfirmDialogBody {...props} /> : null}
    </RadixAlertDialog.Root>
  );
}

function ConfirmDialogBody({
  title,
  description,
  confirmLabel,
  pendingLabel,
  variant = "danger",
  confirmValue,
  confirmInputLabel,
  confirmInputPlaceholder,
  pending = false,
  error = null,
  errorExtra,
  onConfirm,
}: ConfirmDialogProps): React.JSX.Element {
  const { t } = useTranslation();
  const inputId = useId();
  const returnFocus = useReturnFocus();
  const [typed, setTyped] = useState("");

  const blocked = confirmValue !== undefined && typed !== confirmValue;
  const confirmDisabled = pending || blocked;

  return (
    <RadixAlertDialog.Portal>
      <RadixAlertDialog.Overlay className="fixed inset-0 z-[55] bg-black/50" />
      <RadixAlertDialog.Content
        onOpenAutoFocus={returnFocus.onOpenAutoFocus}
        onCloseAutoFocus={returnFocus.onCloseAutoFocus}
        onEscapeKeyDown={(event) => {
          if (pending) {
            event.preventDefault();
          }
        }}
        className={cn(
          "border-line bg-surface text-ink fixed top-1/2 left-1/2 z-[60] max-h-[calc(100vh-2rem)] w-[calc(100vw-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-[var(--radius-md)] border p-4 shadow-[var(--shadow-float)] focus:outline-none min-[600px]:p-[var(--space-5)]",
        )}
      >
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-1">
            <RadixAlertDialog.Title className="heading-3 text-ink wrap-anywhere">
              {title}
            </RadixAlertDialog.Title>
            <RadixAlertDialog.Description className="body text-ink-muted wrap-anywhere">
              {description}
            </RadixAlertDialog.Description>
          </div>

          {confirmValue !== undefined ? (
            <Field
              label={confirmInputLabel ?? ""}
              htmlFor={inputId}
              placeholder={confirmInputPlaceholder}
              value={typed}
              onChange={(event) => setTyped(event.target.value)}
              autoComplete="off"
            />
          ) : null}

          {error !== null ? (
            <ProblemAlert code={error.code} detail={error.detail} requestId={error.requestId} />
          ) : null}
          {errorExtra}

          <div className="flex flex-wrap justify-end gap-2">
            <RadixAlertDialog.Cancel asChild>
              <Button variant="secondary" disabled={pending}>
                {t("common.cancel")}
              </Button>
            </RadixAlertDialog.Cancel>
            <Button variant={variant} disabled={confirmDisabled} onClick={() => void onConfirm()}>
              {pending ? pendingLabel : confirmLabel}
            </Button>
          </div>
        </div>
      </RadixAlertDialog.Content>
    </RadixAlertDialog.Portal>
  );
}
