import { createRoutesFromElements, Route, type RouteObject } from "react-router";
import { AppShell } from "@/components/shell/app-shell";
import { AdminUsersPage } from "@/pages/admin-users-page";
import { AuthCallbackPage } from "@/pages/auth-callback-page";
import { DisabledPage } from "@/pages/disabled-page";
import { HomePage } from "@/pages/home-page";
import { InvitePage } from "@/pages/invite-page";
import { NotFoundPage } from "@/pages/not-found-page";
import { PendingPage } from "@/pages/pending-page";
import { ProfilePage } from "@/pages/profile-page";
import { SectionPlaceholderPage } from "@/pages/section-placeholder-page";
import { SignInPage } from "@/pages/sign-in-page";
import { TeamDetailPage } from "@/pages/team-detail-page";
import { TeamsPage } from "@/pages/teams-page";
import { TokensPage } from "@/pages/tokens-page";
import {
  RequireActive,
  RequireAdmin,
  RequireDisabled,
  RequirePending,
  RequireSignedIn,
} from "@/routes/guards";

export function createAppRoutes(): RouteObject[] {
  return createRoutesFromElements(
    <>
      <Route path="/sign-in" element={<SignInPage />} />
      <Route path="/auth/callback" element={<AuthCallbackPage />} />
      <Route
        path="/pending"
        element={
          <RequirePending>
            <PendingPage />
          </RequirePending>
        }
      />
      <Route
        path="/disabled"
        element={
          <RequireDisabled>
            <DisabledPage />
          </RequireDisabled>
        }
      />
      <Route
        path="/invite"
        element={
          <RequireSignedIn>
            <InvitePage />
          </RequireSignedIn>
        }
      />
      <Route
        path="/"
        element={
          <RequireActive>
            <AppShell />
          </RequireActive>
        }
      >
        <Route index element={<HomePage />} />
        <Route path="profile" element={<ProfilePage />} />
        <Route path="tokens" element={<TokensPage />} />
        <Route path="teams" element={<TeamsPage />} />
        <Route path="teams/:teamId" element={<TeamDetailPage />} />
        <Route
          path="admin/users"
          element={
            <RequireAdmin>
              <AdminUsersPage />
            </RequireAdmin>
          }
        />
        <Route
          path="admin/audit"
          element={
            <RequireAdmin>
              <SectionPlaceholderPage section="audit" />
            </RequireAdmin>
          }
        />
        <Route path="*" element={<NotFoundPage />} />
      </Route>
    </>,
  );
}
