import { useQuery } from "@tanstack/react-query";
import { Outlet } from "react-router";
import { queryKeys } from "@/api/query-keys";
import { unwrap } from "@/api/unwrap";
import { useAuth } from "@/auth/auth-context";
import { MobileNav } from "@/components/shell/mobile-nav";
import { SidebarFrame } from "@/components/shell/sidebar-frame";
import { TooltipProvider } from "@/components/ui/tooltip";

export function AppShell(): React.JSX.Element {
  const { state, apiClient, signOut } = useAuth();
  const isAuthenticated = state.status === "authenticated";
  const isAdmin = isAuthenticated && state.me.user.role === "admin";

  const { data: pendingPage } = useQuery({
    queryKey: queryKeys.adminPendingCount,
    enabled: isAdmin,
    queryFn: async () =>
      unwrap(
        await apiClient.GET("/api/v1/admin/users", {
          params: { query: { status: "pending", page_size: 1 } },
        }),
      ),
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
        <MobileNav me={me} pendingCount={pendingCount} onSignOut={handleSignOut} />
        <SidebarFrame me={me} pendingCount={pendingCount} onSignOut={handleSignOut}>
          <main>
            <div className="mx-auto w-full max-w-[var(--content-max)] px-4 pt-16 pb-24 min-[600px]:px-[var(--space-6)] min-[600px]:pt-[var(--space-5)] min-[600px]:pb-[var(--space-8)]">
              <Outlet />
            </div>
          </main>
        </SidebarFrame>
      </div>
    </TooltipProvider>
  );
}
