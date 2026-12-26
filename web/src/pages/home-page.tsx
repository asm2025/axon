import { useTranslation } from "react-i18next";
import { useAuth } from "@/auth/auth-context";

export function HomePage(): React.JSX.Element | null {
  const { state } = useAuth();
  const { t } = useTranslation();

  if (state.status !== "authenticated") {
    return null;
  }

  return (
    <section className="flex flex-col gap-[var(--space-6)]">
      <div className="flex flex-col gap-1">
        <h1 className="heading-1 text-ink">{t("home.title")}</h1>
        <p className="text-ink-muted body wrap-anywhere">{state.me.user.display_name}</p>
      </div>
      <div className="flex flex-col gap-2">
        <p className="text-ink-muted body">{t("home.body")}</p>
        <h2 className="eyebrow text-ink-muted">{t("home.next_steps")}</h2>
        <ul className="text-ink body flex flex-col gap-1">
          <li>{t("home.create_token")}</li>
          <li>{t("home.create_team")}</li>
        </ul>
      </div>
    </section>
  );
}
