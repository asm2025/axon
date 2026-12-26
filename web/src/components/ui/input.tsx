import { Eye, EyeOff } from "lucide-react";
import { useState, type ComponentProps, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";

export interface InputProps extends ComponentProps<"input"> {
  mono?: boolean;
  invalid?: boolean;
  leadingIcon?: ReactNode;
  adornment?: ReactNode;
}

export function Input({
  className,
  mono = false,
  invalid = false,
  leadingIcon,
  adornment,
  ...props
}: InputProps): React.JSX.Element {
  const [visible, setVisible] = useState(false);
  const { t } = useTranslation();
  const password = props.type === "password";
  const Icon = visible ? EyeOff : Eye;
  const input = (
    <input
      aria-invalid={invalid || undefined}
      data-invalid={invalid ? "" : undefined}
      className={cn(
        "ax-touch border-line-strong bg-raised text-ink placeholder:text-ink-muted focus-visible:border-focus focus-visible:outline-focus disabled:text-ink-faint h-[36px] w-full rounded-[var(--radius-sm)] border px-3 focus-visible:outline-2 focus-visible:outline-offset-2 disabled:cursor-not-allowed",
        mono ? "code" : "body",
        invalid && "border-danger",
        leadingIcon && "pl-9",
        adornment && "pr-16",
        password && (adornment ? "pr-24" : "pr-11"),
        className,
      )}
      {...props}
      type={password && visible ? "text" : props.type}
    />
  );

  if (!leadingIcon && !adornment && !password) {
    return input;
  }

  return (
    <div className="relative flex items-center">
      {leadingIcon ? (
        <span className="text-ink-muted pointer-events-none absolute left-3 flex items-center">
          {leadingIcon}
        </span>
      ) : null}
      {input}
      {adornment ? (
        <span
          className={cn(
            "label-mono text-ink-muted pointer-events-none absolute",
            password ? "right-11" : "right-3",
          )}
        >
          {adornment}
        </span>
      ) : null}
      {password ? (
        <button
          type="button"
          disabled={props.disabled}
          aria-controls={props.id}
          aria-label={t(visible ? "auth.hide_secret" : "auth.show_secret")}
          className="ax-touch text-ink-muted hover:text-ink focus-visible:outline-focus absolute right-0 flex h-full w-11 items-center justify-center rounded-[var(--radius-sm)] focus-visible:outline-2"
          onClick={() => setVisible(!visible)}
        >
          <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}

export interface FieldProps extends Omit<ComponentProps<"input">, "id"> {
  label: string;
  htmlFor: string;
  help?: ReactNode;
  error?: ReactNode;
  mono?: boolean;
  invalid?: boolean;
  leadingIcon?: ReactNode;
  adornment?: ReactNode;
}

export function Field({
  label,
  htmlFor,
  help,
  error,
  mono = false,
  invalid = false,
  leadingIcon,
  adornment,
  className,
  "aria-describedby": callerDescription,
  ...props
}: FieldProps): React.JSX.Element {
  const isInvalid = invalid || Boolean(error);
  const helpId = help ? `${htmlFor}-help` : undefined;
  const errorId = error ? `${htmlFor}-error` : undefined;
  const describedBy = [callerDescription, errorId ?? helpId].filter(Boolean).join(" ") || undefined;
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={htmlFor} className="text-ink text-[13px] leading-[18px] font-medium">
        {label}
      </label>
      <Input
        id={htmlFor}
        mono={mono}
        invalid={isInvalid}
        leadingIcon={leadingIcon}
        adornment={adornment}
        aria-describedby={describedBy}
        className={className}
        {...props}
      />
      {error ? (
        <p id={errorId} className="text-danger caption flex items-center gap-1">
          <span aria-hidden="true">✕</span>
          <span>{error}</span>
        </p>
      ) : help ? (
        <p id={helpId} className="text-ink-muted caption">
          {help}
        </p>
      ) : null}
    </div>
  );
}
