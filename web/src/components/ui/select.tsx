import { ChevronDown } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

export interface SelectProps extends ComponentProps<"select"> {
  invalid?: boolean;
}

export function Select({
  className,
  invalid = false,
  children,
  ...props
}: SelectProps): React.JSX.Element {
  return (
    <div className="relative flex items-center">
      <select
        aria-invalid={invalid || undefined}
        data-invalid={invalid ? "" : undefined}
        className={cn(
          "ax-touch border-line-strong bg-raised text-ink focus-visible:border-focus focus-visible:outline-focus disabled:text-ink-faint body h-[36px] w-full appearance-none rounded-[var(--radius-sm)] border pr-9 pl-3 focus-visible:outline-2 focus-visible:outline-offset-2 disabled:cursor-not-allowed",
          invalid && "border-danger",
          className,
        )}
        {...props}
      >
        {children}
      </select>
      <ChevronDown
        size={16}
        strokeWidth={1.5}
        aria-hidden="true"
        className="text-ink-muted pointer-events-none absolute right-3"
      />
    </div>
  );
}

export interface SelectFieldProps extends Omit<SelectProps, "id"> {
  label: string;
  htmlFor: string;
  help?: ReactNode;
  error?: ReactNode;
}

export function SelectField({
  label,
  htmlFor,
  help,
  error,
  invalid = false,
  className,
  "aria-describedby": callerDescription,
  ...props
}: SelectFieldProps): React.JSX.Element {
  const isInvalid = invalid || Boolean(error);
  const helpId = help ? `${htmlFor}-help` : undefined;
  const errorId = error ? `${htmlFor}-error` : undefined;
  const describedBy = [callerDescription, errorId ?? helpId].filter(Boolean).join(" ") || undefined;
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={htmlFor} className="text-ink text-[13px] leading-[18px] font-medium">
        {label}
      </label>
      <Select
        id={htmlFor}
        invalid={isInvalid}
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
