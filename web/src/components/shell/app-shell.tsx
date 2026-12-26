import { useQuery } from "@tanstack/react-query";
import { Outlet } from "react-router";
import { toApiProblemError } from "@/api/problem";
import { useAuth } from "@/auth/auth-context";
import { MobileNav } from "@/components/shell/mobile-nav";
import { Sidebar } from "@/components/shell/sidebar";
import { TooltipProvider } from "@/components/ui/tooltip";

export function AppShell(): React.JSX.Element {
  const { state, apiClient, signOut } = useAuth();
  const isAuthenticated = state.status === "authenticated";
  const isAdmin = isAuthenticated && state.me.user.role === "admin";

  const { data: pendingPage } = useQuery({
    queryKey: ["admin", "users", "pending-count"],
    enabled: isAdmin,
    queryFn: async () => {
      const result = await apiClient.GET("/api/v1/admin/users", {
        params: { query: { status: "pending", page_size: 1 } },
      });
      if (!result.response.ok || result.data === undefined) {
        throw toApiProblemError(result.error ?? null, result.response);
      }
      return result.data;
    },
  });

  if (state.status !== "authenticated") {
    return <></>;
  }

  const me = state.me;
  const pendingCount = me.user.role === "admin" ? (pendingPage?.total ?? 0) : 0;
  const handleSignOut = () => {
    void signOut();
  };

  return (
    <TooltipProvider>
      <div className="bg-ground min-h-screen">
        <Sidebar me={me} pendingCount={pendingCount} onSignOut={handleSignOut} />
        <MobileNav me={me} pendingCount={pendingCount} onSignOut={handleSignOut} />
        <main className="min-[600px]:pl-[var(--rail-width)] min-[960px]:pl-[var(--sidebar-width)]">
          <div className="mx-auto w-full max-w-[var(--content-max)] px-4 pt-16 pb-24 min-[600px]:px-[var(--space-6)] min-[600px]:pt-[var(--space-7)] min-[600px]:pb-[var(--space-8)]">
            <Outlet />
          </div>
        </main>
      </div>
    </TooltipProvider>
  );
}
