import { useTranslation } from "react-i18next";
import { useAuth } from "@/auth/auth-context";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";
import { Button } from "@/components/ui/button";

export type PlaceholderSection = "profile" | "tokens" | "teams" | "users" | "audit";

export function SectionPlaceholderPage({
  section,
}: {
  section: PlaceholderSection;
}): React.JSX.Element {
  const { state, signOut } = useAuth();
  const { t } = useTranslation();

  return (
    <section className="flex flex-col gap-[var(--space-5)]">
      <h1 className="heading-1 text-ink">{t(`shell.${section}`)}</h1>
      <p className="text-ink-muted text-[14px] leading-[22px]">{t("section.placeholder")}</p>
      {section === "profile" ? (
        <div className="flex flex-col gap-3">
          {state.status === "authenticated" ? (
            <p className="text-ink text-[14px] leading-[22px]">
              {state.me.user.display_name} · {t(`shell.role_${state.me.user.role}`)}
            </p>
          ) : null}
          <ThemeSwitcher variant="labeled" />
          <div>
            <Button variant="secondary" onClick={() => void signOut()}>
              {t("auth.sign_out")}
            </Button>
          </div>
        </div>
      ) : null}
    </section>
  );
}
