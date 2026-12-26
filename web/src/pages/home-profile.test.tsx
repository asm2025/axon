import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { API_KEY_STORAGE_KEY } from "@/auth/storage";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  activeMemberMe,
  apiKeyBootstrap,
  meHandler,
  problem,
  problemResponse,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

const VALID_API_KEY = `axk_${"v".repeat(43)}`;

function signedInUser(overrides: Partial<OidcUserLike> = {}): OidcUserLike {
  return {
    access_token: "token-1",
    refresh_token: "refresh-1",
    id_token: "id-1",
    expired: false,
    ...overrides,
  };
}

function makeManager() {
  return {
    getUser: vi.fn<OidcUserManagerLike["getUser"]>(async () => signedInUser()),
    signinRedirect: vi.fn<OidcUserManagerLike["signinRedirect"]>(async () => undefined),
    signinRedirectCallback: vi.fn<OidcUserManagerLike["signinRedirectCallback"]>(async () => {
      throw new Error("signinRedirectCallback was not configured");
    }),
    signinSilent: vi.fn<OidcUserManagerLike["signinSilent"]>(async () => null),
    revokeTokens: vi.fn<OidcUserManagerLike["revokeTokens"]>(async () => undefined),
    removeUser: vi.fn<OidcUserManagerLike["removeUser"]>(async () => undefined),
    signoutRedirect: vi.fn<OidcUserManagerLike["signoutRedirect"]>(async () => undefined),
  };
}

function meWithTeam() {
  const me = activeMemberMe();
  return {
    ...me,
    teams: [
      {
        team: {
          id: "t-core",
          name: "Core platform",
          created_at: "2026-01-01T00:00:00Z",
        },
        role: "owner" as "owner" | "member",
        invited_by: null,
      },
    ],
  };
}

describe("Home and Profile pages", () => {
  beforeAll(() => {
    server.listen({ onUnhandledFrame: "error" });
  });

  beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
    document.documentElement.removeAttribute("data-theme");
  });

  afterEach(() => {
    server.resetHandlers();
    window.sessionStorage.clear();
    window.localStorage.clear();
    vi.restoreAllMocks();
  });

  afterAll(() => {
    server.close();
  });

  it("home_shows_account_summary_and_links_to_tokens_and_teams", async () => {
    const me = meWithTeam();
    me.teams.push({
      team: { id: "t-infra", name: "Infra", created_at: "2026-01-02T00:00:00Z" },
      role: "member",
      invited_by: null,
    });
    server.use(meHandler(me));
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Home" });
    const main = within(screen.getByRole("main"));
    const name = main.getByText("Mia Member");
    expect(name).toHaveClass("wrap-anywhere");
    expect(main.getByText("member@axongw.dev")).toBeInTheDocument();
    expect(main.getByText("active")).toBeInTheDocument();
    expect(main.getByRole("link", { name: /2/ })).toHaveAttribute("href", "/teams");
    expect(main.getByRole("link", { name: "Create a gateway token" })).toHaveAttribute(
      "href",
      "/tokens",
    );
    expect(main.getByRole("link", { name: "Create a team" })).toHaveAttribute("href", "/teams");
  });

  it("profile_oidc_shows_read_only_idp_fields_account_link_teams_and_delete", async () => {
    server.use(meHandler(meWithTeam()));
    renderApp({ userManager: makeManager(), initialEntries: ["/profile"] });
    await screen.findByRole("heading", { name: "Profile" });
    const main = within(screen.getByRole("main"));
    expect(main.getByText("Mia Member")).toHaveClass("wrap-anywhere");
    expect(main.getByText("member@axongw.dev")).toBeInTheDocument();
    const accountLink = main.getByRole("link", {
      name: "Manage account at identity provider",
    });
    expect(accountLink).toHaveAttribute("href", "https://axongw.local:8080/ui/console/users/me");
    expect(accountLink).toHaveAttribute("target", "_blank");
    expect(accountLink).toHaveAttribute("rel", "noopener noreferrer");
    expect(main.getByText("member")).toBeInTheDocument();
    expect(main.getByText("active")).toBeInTheDocument();
    const teamLink = main.getByRole("link", { name: /Core platform/ });
    expect(teamLink).toHaveAttribute("href", "/teams/t-core");
    expect(teamLink).toHaveClass("ax-touch");
    expect(main.getByText("owner")).toBeInTheDocument();
    expect(main.getByRole("button", { name: "Sign out" })).toBeInTheDocument();
    expect(main.getByRole("button", { name: "Delete my axon account" })).toBeInTheDocument();
  });

  it("profile_ignores_unsafe_account_url_scheme", async () => {
    const me = activeMemberMe();
    server.use(meHandler({ ...me, account_url: "javascript:alert(1)" }));
    renderApp({ userManager: makeManager(), initialEntries: ["/profile"] });
    await screen.findByRole("heading", { name: "Profile" });
    expect(
      screen.queryByRole("link", { name: "Manage account at identity provider" }),
    ).not.toBeInTheDocument();
  });

  it("profile_api_key_mode_explains_local_key_and_hides_idp_and_deletion", async () => {
    window.sessionStorage.setItem(API_KEY_STORAGE_KEY, VALID_API_KEY);
    server.use(meHandler(meWithTeam()));
    renderApp({ bootstrap: apiKeyBootstrap(), initialEntries: ["/profile"] });
    await screen.findByRole("heading", { name: "Profile" });
    const main = within(screen.getByRole("main"));
    expect(
      main.getByText(/This deployment uses one local key/, { exact: false }),
    ).toBeInTheDocument();
    expect(main.getByText("member")).toBeInTheDocument();
    expect(main.getByText("active")).toBeInTheDocument();
    expect(main.getByRole("link", { name: /Core platform/ })).toBeInTheDocument();
    expect(main.getByRole("button", { name: "Sign out" })).toBeInTheDocument();
    expect(main.queryByText("member@axongw.dev")).not.toBeInTheDocument();
    expect(
      main.queryByRole("link", { name: "Manage account at identity provider" }),
    ).not.toBeInTheDocument();
    expect(main.queryByRole("button", { name: "Delete my axon account" })).not.toBeInTheDocument();
  });

  it("delete_account_signs_out_cleanly_after_204", async () => {
    let deleteBody: unknown = null;
    server.use(
      meHandler(meWithTeam()),
      http.delete(`${API_ORIGIN}/api/v1/me`, async ({ request }) => {
        deleteBody = await request.json();
        return new HttpResponse(null, { status: 204 });
      }),
    );
    const manager = makeManager();
    renderApp({ userManager: manager, initialEntries: ["/profile"] });
    await screen.findByRole("heading", { name: "Profile" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Delete my axon account" }));
    const dialog = await screen.findByRole("alertdialog");
    const confirmButton = within(dialog).getByRole("button", { name: "Delete my axon account" });
    expect(confirmButton).toBeDisabled();
    await user.type(within(dialog).getByLabelText("Display name"), "Mia Member");
    expect(confirmButton).toBeEnabled();
    await user.click(confirmButton);
    await waitFor(() => expect(deleteBody).toEqual({ confirm_display_name: "Mia Member" }));
    await waitFor(() => expect(manager.revokeTokens).toHaveBeenCalledTimes(1));
    expect(manager.removeUser).toHaveBeenCalledTimes(1);
    expect(manager.signoutRedirect).toHaveBeenCalledTimes(1);
  });

  it("delete_account_sole_team_owner_names_blocking_teams_and_links_to_them", async () => {
    server.use(
      meHandler(meWithTeam()),
      http.delete(`${API_ORIGIN}/api/v1/me`, () =>
        problemResponse(
          {
            ...problem("sole_team_owner", 409, "req-sole"),
            teams: ["t-core", "t-unknown"],
          },
          409,
        ),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/profile"] });
    await screen.findByRole("heading", { name: "Profile" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Delete my axon account" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.type(within(dialog).getByLabelText("Display name"), "Mia Member");
    await user.click(within(dialog).getByRole("button", { name: "Delete my axon account" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("sole_team_owner");
    const teamLink = within(dialog).getByRole("link", { name: "Core platform" });
    expect(teamLink).toHaveAttribute("href", "/teams/t-core");
    expect(teamLink).toHaveClass("ax-touch");
    const fallback = within(dialog).getByText("t-unknown");
    expect(fallback).toHaveClass("label-mono");
  });

  it("delete_account_last_admin_shows_problem_alert", async () => {
    server.use(
      meHandler(meWithTeam()),
      http.delete(`${API_ORIGIN}/api/v1/me`, () =>
        problemResponse(problem("last_admin", 409, "req-last-admin"), 409),
      ),
    );
    const { getAuth } = renderApp({ userManager: makeManager(), initialEntries: ["/profile"] });
    await screen.findByRole("heading", { name: "Profile" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Delete my axon account" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.type(within(dialog).getByLabelText("Display name"), "Mia Member");
    await user.click(within(dialog).getByRole("button", { name: "Delete my axon account" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "axon needs at least one active administrator.",
    );
    expect(getAuth().state.status).toBe("authenticated");
  });
});
