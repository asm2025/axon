import { QueryClientProvider } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { RouterProvider, createBrowserRouter } from "react-router";
import { ApiProblemError, isApiProblemError } from "@/api/problem";
import { createQueryClient } from "@/api/query-client";
import { AuthProvider } from "@/auth/auth-provider";
import { StatusLayout } from "@/components/shell/status-layout";
import { Toaster } from "@/components/ui/toaster";
import { loadBootstrapConfig, type BootstrapConfig } from "@/config/runtime";
import { BootstrapErrorPage } from "@/pages/bootstrap-error-page";
import { createAppRoutes } from "@/router";
import { ThemeProvider } from "@/theme/theme";

function toBootstrapProblemError(caught: unknown): ApiProblemError {
  if (isApiProblemError(caught)) {
    return caught;
  }
  const detail = caught instanceof Error && caught.message.length > 0 ? caught.message : null;
  return new ApiProblemError({
    status: 0,
    code: "unknown",
    title: "axon could not start",
    requestId: null,
    detail,
    teams: null,
    retryAfterSeconds: null,
  });
}

export function App(): React.JSX.Element {
  const { t } = useTranslation();
  const [queryClient] = useState(() => createQueryClient());
  const router = useMemo(() => createBrowserRouter(createAppRoutes()), []);
  const [bootstrap, setBootstrap] = useState<BootstrapConfig | null>(null);
  const [error, setError] = useState<ApiProblemError | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let active = true;
    void loadBootstrapConfig()
      .then((config) => {
        if (active) {
          setBootstrap(config);
        }
      })
      .catch((caught: unknown) => {
        if (!active) {
          return;
        }
        setError(toBootstrapProblemError(caught));
      });
    return () => {
      active = false;
    };
  }, [attempt]);

  function handleRetry(): void {
    setError(null);
    setBootstrap(null);
    setAttempt((value) => value + 1);
  }

  return (
    <ThemeProvider>
      {bootstrap === null ? (
        error !== null ? (
          <BootstrapErrorPage error={error} onRetry={handleRetry} />
        ) : (
          <StatusLayout>
            <p role="status" className="body text-ink-muted">
              {t("bootstrap.loading")}
            </p>
          </StatusLayout>
        )
      ) : (
        <QueryClientProvider client={queryClient}>
          <AuthProvider bootstrap={bootstrap}>
            <RouterProvider router={router} />
            <Toaster />
          </AuthProvider>
        </QueryClientProvider>
      )}
    </ThemeProvider>
  );
}
