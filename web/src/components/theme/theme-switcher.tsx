import { Monitor, Moon, Sun } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useTheme, type ThemePreference } from "@/theme/use-theme";
import { cn } from "@/lib/utils";

const OPTIONS: { value: ThemePreference; icon: typeof Monitor; key: string }[] = [
  { value: "system", icon: Monitor, key: "theme.system" },
  { value: "light", icon: Sun, key: "theme.light" },
  { value: "dark", icon: Moon, key: "theme.dark" },
];

export function ThemeSwitcher({
  variant = "compact",
  className,
}: {
  variant?: "compact" | "labeled";
  className?: string;
}): React.JSX.Element {
  const { preference, setPreference } = useTheme();
  const { t } = useTranslation();

  return (
    <div
      role="group"
      aria-label={t("theme.label")}
      className={cn(
        "border-line bg-raised inline-flex items-center gap-0.5 rounded-[var(--radius-sm)] border p-0.5",
        className,
      )}
    >
      {OPTIONS.map((option) => {
        const Icon = option.icon;
        const label = t(option.key);
        const active = preference === option.value;
        return (
          <button
            key={option.value}
            type="button"
            aria-label={label}
            title={label}
            aria-pressed={active}
            onClick={() => setPreference(option.value)}
            className={cn(
              "ax-touch focus-visible:outline-focus inline-flex h-7 cursor-pointer items-center justify-center gap-1.5 rounded-[var(--radius-xs)] px-2 text-[13px] leading-[18px] font-medium transition-colors duration-120 ease-out focus-visible:outline-2 focus-visible:outline-offset-2",
              active ? "bg-surface text-ink ring-line ring-1" : "text-ink-muted hover:text-ink",
            )}
          >
            <Icon strokeWidth={1.5} aria-hidden="true" className="size-5 min-[600px]:size-4" />
            {variant === "labeled" ? <span>{label}</span> : null}
          </button>
        );
      })}
    </div>
  );
}
