import { Slot } from "radix-ui";
import { cva } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  "ax-touch inline-flex cursor-pointer items-center justify-center gap-2 rounded-[var(--radius-sm)] border text-[14px] leading-[22px] font-medium transition-colors duration-120 ease-out focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus disabled:pointer-events-none disabled:border-line disabled:bg-transparent disabled:text-ink-faint",
  {
    variants: {
      variant: {
        primary: "border-transparent bg-accent text-on-accent",
        secondary: "border-line bg-raised text-ink hover:bg-surface",
        ghost: "border-transparent bg-transparent text-ink-muted hover:bg-raised hover:text-ink",
        danger: "border-line bg-transparent text-danger hover:bg-raised",
      },
      size: {
        default: "h-[34px] px-3",
        sm: "h-[28px] px-2 text-[12px] leading-[18px]",
        icon: "h-[34px] w-[34px] p-0",
      },
    },
    defaultVariants: {
      variant: "primary",
      size: "default",
    },
  },
);

export interface ButtonProps extends ComponentProps<"button"> {
  variant?: "primary" | "secondary" | "ghost" | "danger";
  size?: "default" | "sm" | "icon";
  asChild?: boolean;
}

export function Button({
  className,
  variant,
  size,
  asChild = false,
  type,
  ...props
}: ButtonProps): React.JSX.Element {
  const Comp = asChild ? Slot.Root : "button";
  return (
    <Comp
      type={asChild ? undefined : (type ?? "button")}
      className={cn(buttonVariants({ variant, size }), className)}
      {...props}
    />
  );
}
