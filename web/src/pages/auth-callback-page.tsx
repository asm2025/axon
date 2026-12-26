import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router";
import { useAuth } from "@/auth/auth-context";
import { StatusLayout } from "@/components/shell/status-layout";

export function AuthCallbackPage(): React.JSX.Element {
  const { bootstrap, completeOidcCallback } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const { t } = useTranslation();

  useEffect(() => {
    const url = `${window.location.origin}${location.pathname}${location.search}${location.hash}`;
    let active = true;
    void completeOidcCallback(url).then((result) => {
      if (!active) {
        return;
      }
      if (result.ok) {
        navigate(result.returnTo, { replace: true });
      } else {
        navigate("/sign-in", { replace: true });
      }
    });
    return () => {
      active = false;
    };
  }, [completeOidcCallback, location.hash, location.pathname, location.search, navigate]);

  return (
    <StatusLayout env={bootstrap.runtime.env}>
      <div className="flex flex-col gap-1">
        <h1 className="heading-2 text-ink">{t("auth.callback_title")}</h1>
        <p className="text-ink-muted text-[14px] leading-[22px]">{t("auth.callback_body")}</p>
      </div>
    </StatusLayout>
  );
}
