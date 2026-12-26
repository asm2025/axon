import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

export interface InputProps extends ComponentProps<"input"> {
  mono?: boolean;
  invalid?: boolean;
}

export function Input({
  className,
  mono = false,
  invalid = false,
  ...props
}: InputProps): React.JSX.Element {
  return (
    <input
      aria-invalid={invalid || undefined}
      data-invalid={invalid ? "" : undefined}
      className={cn(
        "ax-touch border-line-strong bg-raised text-ink placeholder:text-ink-faint focus-visible:border-focus focus-visible:outline-focus disabled:text-ink-faint h-[34px] w-full rounded-[var(--radius-sm)] border px-3 text-[14px] leading-[22px] focus-visible:outline-2 focus-visible:outline-offset-2 disabled:cursor-not-allowed",
        mono && "label-mono",
        invalid && "border-danger",
        className,
      )}
      {...props}
    />
  );
}

export interface FieldProps extends Omit<ComponentProps<"input">, "id"> {
  label: string;
  htmlFor: string;
  help?: ReactNode;
  error?: ReactNode;
  mono?: boolean;
  invalid?: boolean;
}

export function Field({
  label,
  htmlFor,
  help,
  error,
  mono = false,
  invalid = false,
  className,
  ...props
}: FieldProps): React.JSX.Element {
  const isInvalid = invalid || Boolean(error);
  const helpId = help ? `${htmlFor}-help` : undefined;
  const errorId = error ? `${htmlFor}-error` : undefined;
  const describedBy = errorId ?? helpId;
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={htmlFor} className="text-ink text-[14px] leading-[22px] font-medium">
        {label}
      </label>
      <Input
        id={htmlFor}
        mono={mono}
        invalid={isInvalid}
        aria-describedby={describedBy}
        className={className}
        {...props}
      />
      {error ? (
        <p id={errorId} className="text-danger flex items-center gap-1 text-[12px] leading-[18px]">
          <span aria-hidden="true">✕</span>
          <span>{error}</span>
        </p>
      ) : help ? (
        <p id={helpId} className="text-ink-muted text-[12px] leading-[18px]">
          {help}
        </p>
      ) : null}
    </div>
  );
}
