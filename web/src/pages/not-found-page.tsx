import { useTranslation } from "react-i18next";

export function NotFoundPage(): React.JSX.Element {
  const { t } = useTranslation();
  return (
    <section className="flex flex-col gap-2">
      <h1 className="heading-1 text-ink">{t("not_found.title")}</h1>
      <p className="text-ink-muted text-[14px] leading-[22px]">{t("not_found.body")}</p>
    </section>
  );
}
