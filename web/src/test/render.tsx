import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import { StrictMode } from "react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { AuthProvider } from "@/auth/auth-provider";
import type { OidcUserManagerLike } from "@/auth/oidc";
import { Toaster } from "@/components/ui/toaster";
import type { BootstrapConfig } from "@/config/runtime";
import { createAppRoutes } from "@/router";
import { API_ORIGIN, oidcAuthConfig } from "@/test/msw/handlers";
import { ThemeProvider } from "@/theme/theme";

export interface RenderAppOptions {
  bootstrap?: BootstrapConfig;
  userManager?: OidcUserManagerLike;
  initialEntries?: string[];
  strict?: boolean;
}

export function renderApp(options: RenderAppOptions = {}) {
  const bootstrap = options.bootstrap ?? {
    runtime: { apiBaseUrl: API_ORIGIN, env: "development" as const },
    auth: oidcAuthConfig(),
  };
  const initialEntries = options.initialEntries ?? ["/"];
  const initialEntry = initialEntries[0] ?? "/";
  const userManager = options.userManager;
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const router = createMemoryRouter(createAppRoutes(), { initialEntries });
  const tree = (
    <QueryClientProvider client={queryClient}>
      <ThemeProvider>
        <AuthProvider
          bootstrap={bootstrap}
          userManagerFactory={userManager ? () => userManager : undefined}
          initialPath={initialEntry}
        >
          <RouterProvider router={router} />
          <Toaster />
        </AuthProvider>
      </ThemeProvider>
    </QueryClientProvider>
  );
  const rendered = render(options.strict ? <StrictMode>{tree}</StrictMode> : tree);
  return { ...rendered, router, queryClient };
}
