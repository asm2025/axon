import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { delay, http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { components } from "@/api/schema";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  WEB_ORIGIN,
  activeMemberMe,
  meHandler,
  problem,
  problemResponse,
  sampleInvite,
  sampleTeam,
  sampleTeamDetail,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

type Me = components["schemas"]["Me"];
type Team = components["schemas"]["Team"];
type TeamDetail = components["schemas"]["TeamDetail"];
type TeamMember = components["schemas"]["TeamMember"];
type TeamMembership = components["schemas"]["TeamMembership"];
type Invite = components["schemas"]["Invite"];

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

function membership(team: Team, role: "owner" | "member"): TeamMembership {
  return { team, role, invited_by: null };
}

function member(
  overrides: Partial<TeamMember> & Pick<TeamMember, "user_id" | "display_name">,
): TeamMember {
  return {
    email: `${overrides.user_id}@axongw.dev`,
    joined_at: "2026-01-01T00:00:00Z",
    role: "member",
    status: "active",
    ...overrides,
  };
}

function meWith(userId: string, teams: TeamMembership[]): Me {
  const base = activeMemberMe();
  return { ...base, user: { ...base.user, id: userId }, teams };
}

function rowOf(text: string): HTMLElement {
  const cell = screen.getAllByText(text).find((element) => element.closest("tr") !== null);
  const row = cell?.closest("tr") ?? null;
  if (row === null) {
    throw new Error(`No row for ${text}.`);
  }
  return row;
}

function watchSessionLoading(): { seen: string[]; stop: () => void } {
  const seen: string[] = [];
  const observer = new MutationObserver(() => {
    if (document.body.textContent?.includes("Checking your session…")) {
      seen.push("loading");
    }
  });
  observer.observe(document.body, { subtree: true, childList: true, characterData: true });
  return { seen, stop: () => observer.disconnect() };
}

describe("Teams pages", () => {
  beforeAll(() => {
    server.listen({ onUnhandledFrame: "error" });
  });

  beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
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

  it("teams_list_and_create_team_navigates_to_new_team", async () => {
    const core = sampleTeam({ id: "t-core", name: "Core platform" });
    const platform = sampleTeam({ id: "t-platform", name: "Platform" });
    let currentMe = meWith("u-self", [membership(core, "owner")]);
    let meCalls = 0;
    let teamListCalls = 0;
    let postBody: unknown = null;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => {
        teamListCalls += 1;
        return HttpResponse.json(currentMe.teams);
      }),
      http.post(`${API_ORIGIN}/api/v1/teams`, async ({ request }) => {
        postBody = await request.json();
        currentMe = meWith("u-self", [...currentMe.teams, membership(platform, "owner")]);
        return HttpResponse.json(platform, { status: 201 });
      }),
      http.get(`${API_ORIGIN}/api/v1/teams/t-platform`, () =>
        HttpResponse.json(sampleTeamDetail({ team: platform, role: "owner", members: [] })),
      ),
      http.get(`${API_ORIGIN}/api/v1/teams/t-platform/invites`, () => HttpResponse.json([])),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/teams"] });
    await screen.findByRole("heading", { name: "Teams" });
    expect(await screen.findByText("Core platform")).toBeInTheDocument();
    expect(screen.getByText("owner")).toBeInTheDocument();

    const loading = watchSessionLoading();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Create team" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Team name"), "Platform");
    await user.click(within(dialog).getByRole("button", { name: "Create team" }));
    await waitFor(() => expect(postBody).toEqual({ name: "Platform" }));
    await screen.findByRole("heading", { name: "Platform" });
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams/t-platform"));
    expect(await screen.findByText("No open invites.")).toBeInTheDocument();
    expect(meCalls).toBeGreaterThanOrEqual(2);
    expect(teamListCalls).toBeGreaterThanOrEqual(2);
    loading.stop();
    expect(loading.seen).toEqual([]);
  });

  it("team_owner_renames_creates_invite_with_web_url_fragment_and_revokes_invite", async () => {
    const core = sampleTeam({ id: "t-core", name: "Core platform" });
    let currentMe = meWith("u-self", [membership(core, "owner")]);
    let meCalls = 0;
    let detail: TeamDetail = sampleTeamDetail({
      team: core,
      role: "owner",
      members: [member({ user_id: "u-self", display_name: "Mia Member", role: "owner" })],
    });
    let invites: Invite[] = [sampleInvite({ id: "inv-1", team_id: "t-core", email: null })];
    let renameBody: unknown = null;
    let inviteBody: unknown = null;
    let deletedInvite: string | null = null;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-core`, () => HttpResponse.json(detail)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-core/invites`, () => HttpResponse.json(invites)),
      http.patch(`${API_ORIGIN}/api/v1/teams/t-core`, async ({ request }) => {
        renameBody = await request.json();
        const renamed = { ...core, name: "Core 2" };
        detail = { ...detail, team: renamed };
        currentMe = meWith("u-self", [membership(renamed, "owner")]);
        return HttpResponse.json(renamed);
      }),
      http.post(`${API_ORIGIN}/api/v1/teams/t-core/invites`, async ({ request }) => {
        inviteBody = await request.json();
        return HttpResponse.json(
          {
            code: "axi_abc",
            invite: sampleInvite({
              id: "inv-new",
              team_id: "t-core",
              email: "member@example.com",
            }),
          },
          { status: 201 },
        );
      }),
      http.delete(`${API_ORIGIN}/api/v1/teams/t-core/invites/:inviteId`, ({ params }) => {
        deletedInvite = String(params.inviteId);
        invites = invites.filter((invite) => invite.id !== params.inviteId);
        return new HttpResponse(null, { status: 204 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-core"] });
    await screen.findByRole("heading", { name: "Core platform" });
    const user = userEvent.setup();

    await user.click(screen.getByRole("button", { name: "Rename" }));
    const renameDialog = await screen.findByRole("dialog");
    const nameInput = within(renameDialog).getByLabelText("Team name");
    expect(nameInput).toHaveValue("Core platform");
    await user.clear(nameInput);
    await user.type(nameInput, "Core 2");
    await user.click(within(renameDialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(renameBody).toEqual({ name: "Core 2" }));
    await screen.findByRole("heading", { name: "Core 2" });
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));

    await user.click(screen.getByRole("button", { name: "Invite member" }));
    const inviteDialog = await screen.findByRole("dialog");
    await user.type(within(inviteDialog).getByLabelText("Email"), "member@example.com");
    await user.click(within(inviteDialog).getByRole("button", { name: "Create invite" }));
    await waitFor(() => expect(inviteBody).toEqual({ email: "member@example.com" }));
    expect(
      await within(inviteDialog).findByText(`${WEB_ORIGIN}/invite#axi_abc`),
    ).toBeInTheDocument();
    expect(within(inviteDialog).getByText(/will not be shown again/)).toBeInTheDocument();
    expect(within(inviteDialog).getByRole("button", { name: "Copy" })).toBeInTheDocument();
    await user.click(within(inviteDialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    const inviteRow = rowOf("Anyone with the link");
    await user.click(within(inviteRow).getByRole("button", { name: "Revoke" }));
    const revokeDialog = await screen.findByRole("alertdialog");
    expect(revokeDialog).toHaveTextContent("Anyone with the link");
    await user.click(within(revokeDialog).getByRole("button", { name: "Revoke" }));
    await waitFor(() => expect(deletedInvite).toBe("inv-1"));
    await waitFor(() => expect(screen.queryByText("Anyone with the link")).not.toBeInTheDocument());
  });

  it("create_invite_omits_a_blank_email", async () => {
    const core = sampleTeam({ id: "t-core", name: "Core platform" });
    const currentMe = meWith("u-self", [membership(core, "owner")]);
    const bodies: unknown[] = [];
    server.use(
      meHandler(currentMe),
      http.get(`${API_ORIGIN}/api/v1/teams/t-core`, () =>
        HttpResponse.json(
          sampleTeamDetail({
            team: core,
            role: "owner",
            members: [member({ user_id: "u-self", display_name: "Mia Member", role: "owner" })],
          }),
        ),
      ),
      http.get(`${API_ORIGIN}/api/v1/teams/t-core/invites`, () => HttpResponse.json([])),
      http.post(`${API_ORIGIN}/api/v1/teams/t-core/invites`, async ({ request }) => {
        bodies.push(await request.json());
        return HttpResponse.json(
          { code: "axi_blank", invite: sampleInvite({ id: "inv-blank", team_id: "t-core" }) },
          { status: 201 },
        );
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-core"] });
    await screen.findByRole("heading", { name: "Core platform" });
    const user = userEvent.setup();

    await user.click(screen.getByRole("button", { name: "Invite member" }));
    let dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Create invite" }));
    await within(dialog).findByText(/will not be shown again/);
    await user.click(within(dialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await user.click(screen.getByRole("button", { name: "Invite member" }));
    dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Email"), "   ");
    await user.click(within(dialog).getByRole("button", { name: "Create invite" }));
    await waitFor(() => expect(bodies).toHaveLength(2));
    for (const body of bodies) {
      expect(body).not.toHaveProperty("email");
    }
  });

  it("closing_invite_reveal_clears_link_from_dom_storage_and_caches", async () => {
    const core = sampleTeam({ id: "t-core", name: "Core platform" });
    const code = "axi_secret123";
    server.use(
      meHandler(meWith("u-self", [membership(core, "owner")])),
      http.get(`${API_ORIGIN}/api/v1/teams/t-core`, () =>
        HttpResponse.json(
          sampleTeamDetail({
            team: core,
            role: "owner",
            members: [member({ user_id: "u-self", display_name: "Mia Member", role: "owner" })],
          }),
        ),
      ),
      http.get(`${API_ORIGIN}/api/v1/teams/t-core/invites`, () => HttpResponse.json([])),
      http.post(`${API_ORIGIN}/api/v1/teams/t-core/invites`, () =>
        HttpResponse.json(
          { code, invite: sampleInvite({ id: "inv-secret", team_id: "t-core" }) },
          { status: 201 },
        ),
      ),
    );
    const { queryClient } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/teams/t-core"],
    });
    await screen.findByRole("heading", { name: "Core platform" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Invite member" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Create invite" }));
    expect(await within(dialog).findByText(`${WEB_ORIGIN}/invite#${code}`)).toBeInTheDocument();

    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    expect(document.body.textContent).not.toContain(code);
    expect(JSON.stringify(window.localStorage)).not.toContain(code);
    expect(JSON.stringify(window.sessionStorage)).not.toContain(code);
    const queryEntries = queryClient
      .getQueryCache()
      .getAll()
      .map((query) => ({ key: query.queryKey, state: query.state.data, error: query.state.error }));
    expect(JSON.stringify(queryEntries)).not.toContain(code);
    const mutationStates = queryClient
      .getMutationCache()
      .getAll()
      .map((mutation) => mutation.state);
    expect(JSON.stringify(mutationStates)).not.toContain(code);

    await user.click(screen.getByRole("button", { name: "Invite member" }));
    const secondDialog = await screen.findByRole("dialog");
    await user.click(within(secondDialog).getByRole("button", { name: "Create invite" }));
    expect(
      await within(secondDialog).findByText(`${WEB_ORIGIN}/invite#${code}`),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(document.body.textContent).not.toContain(code);
    expect(JSON.stringify(window.localStorage)).not.toContain(code);
    expect(JSON.stringify(window.sessionStorage)).not.toContain(code);
    expect(
      JSON.stringify(
        queryClient
          .getQueryCache()
          .getAll()
          .map((query) => ({ key: query.queryKey, data: query.state.data })),
      ),
    ).not.toContain(code);
    expect(
      JSON.stringify(
        queryClient
          .getMutationCache()
          .getAll()
          .map((mutation) => mutation.state),
      ),
    ).not.toContain(code);
  });

  it("team_owner_changes_roles_removes_member_handles_last_owner_and_deletes_team", async () => {
    const team = sampleTeam({ id: "t-team", name: "Core" });
    let detail: TeamDetail = sampleTeamDetail({
      team,
      role: "owner",
      members: [
        member({ user_id: "u-self", display_name: "Mia Member", role: "owner" }),
        member({ user_id: "u-other", display_name: "Otto Owner", role: "owner" }),
        member({ user_id: "u-active", display_name: "Avery Active", role: "member" }),
        member({ user_id: "u-pending", display_name: "Pat Pending", status: "pending" }),
      ],
    });
    const roleCalls: { userId: string; body: unknown }[] = [];
    let removedMember: string | null = null;
    let deleteBody: unknown = null;
    let detailCalls = 0;
    let inviteCalls = 0;
    let countsAtDelete = { detail: 0, invites: 0 };
    server.use(
      meHandler(meWith("u-self", [membership(team, "owner")])),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json([])),
      http.get(`${API_ORIGIN}/api/v1/teams/t-team`, () => {
        detailCalls += 1;
        return HttpResponse.json(detail);
      }),
      http.get(`${API_ORIGIN}/api/v1/teams/t-team/invites`, () => {
        inviteCalls += 1;
        return HttpResponse.json([]);
      }),
      http.patch(
        `${API_ORIGIN}/api/v1/teams/t-team/members/:userId`,
        async ({ request, params }) => {
          const body = await request.json();
          const userId = String(params.userId);
          roleCalls.push({ userId, body });
          if (userId === "u-other") {
            return problemResponse(problem("last_team_owner", 409, "req-last-owner"), 409);
          }
          detail = {
            ...detail,
            members: detail.members.map((entry) =>
              entry.user_id === userId ? { ...entry, role: "owner" } : entry,
            ),
          };
          return new HttpResponse(null, { status: 204 });
        },
      ),
      http.delete(`${API_ORIGIN}/api/v1/teams/t-team/members/:userId`, ({ params }) => {
        removedMember = String(params.userId);
        detail = {
          ...detail,
          members: detail.members.filter((entry) => entry.user_id !== params.userId),
        };
        return new HttpResponse(null, { status: 204 });
      }),
      http.delete(`${API_ORIGIN}/api/v1/teams/t-team`, async ({ request }) => {
        deleteBody = await request.json();
        countsAtDelete = { detail: detailCalls, invites: inviteCalls };
        return new HttpResponse(null, { status: 204 });
      }),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-team"] });
    await screen.findByRole("heading", { name: "Core" });
    const user = userEvent.setup();

    const activeRow = rowOf("Avery Active");
    await user.click(within(activeRow).getByRole("button", { name: "Make owner" }));
    await waitFor(() =>
      expect(roleCalls).toContainEqual({ userId: "u-active", body: { role: "owner" } }),
    );

    const pendingRow = rowOf("Pat Pending");
    expect(within(pendingRow).getByRole("button", { name: "Make owner" })).toBeDisabled();

    const otherRow = rowOf("Otto Owner");
    await user.click(within(otherRow).getByRole("button", { name: "Make member" }));
    let dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Make member" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("last_team_owner");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());

    const removableRow = rowOf("Avery Active");
    await user.click(within(removableRow).getByRole("button", { name: "Remove" }));
    dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("Avery Active");
    await user.click(within(dialog).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(removedMember).toBe("u-active"));
    await waitFor(() => expect(screen.queryByText("Avery Active")).not.toBeInTheDocument());

    await user.click(screen.getByRole("button", { name: "Delete team" }));
    dialog = await screen.findByRole("alertdialog");
    const deleteButton = within(dialog).getByRole("button", { name: "Delete team" });
    expect(deleteButton).toBeDisabled();
    await user.type(within(dialog).getByLabelText("Team name"), "Core");
    await user.click(deleteButton);
    await waitFor(() => expect(deleteBody).toEqual({ confirm_name: "Core" }));
    await screen.findByRole("heading", { name: "Teams" });
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams"));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(detailCalls).toBe(countsAtDelete.detail);
    expect(inviteCalls).toBe(countsAtDelete.invites);
  });

  it("owner_demoting_self_refreshes_me_and_loses_owner_controls", async () => {
    const team = sampleTeam({ id: "t-team", name: "Core" });
    let currentMe = meWith("u-self", [membership(team, "owner")]);
    let detail: TeamDetail = sampleTeamDetail({
      team,
      role: "owner",
      members: [
        member({ user_id: "u-self", display_name: "Mia Member", role: "owner" }),
        member({ user_id: "u-other", display_name: "Otto Owner", role: "owner" }),
      ],
    });
    let meCalls = 0;
    let inviteCalls = 0;
    let roleBody: unknown = null;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-team`, () => HttpResponse.json(detail)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-team/invites`, () => {
        inviteCalls += 1;
        return HttpResponse.json([]);
      }),
      http.patch(`${API_ORIGIN}/api/v1/teams/t-team/members/:userId`, async ({ request }) => {
        roleBody = await request.json();
        detail = {
          ...detail,
          role: "member",
          members: detail.members.map((entry) =>
            entry.user_id === "u-self" ? { ...entry, role: "member" } : entry,
          ),
        };
        currentMe = meWith("u-self", [membership(team, "member")]);
        return new HttpResponse(null, { status: 204 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-team"] });
    await screen.findByRole("heading", { name: "Core" });
    await waitFor(() => expect(inviteCalls).toBe(1));
    const user = userEvent.setup();
    const selfRow = rowOf("Mia Member");
    await user.click(within(selfRow).getByRole("button", { name: "Make member" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Make member" }));
    await waitFor(() => expect(roleBody).toEqual({ role: "member" }));
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Invite member" })).not.toBeInTheDocument(),
    );
    expect(screen.queryByRole("button", { name: "Rename" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Delete team" })).not.toBeInTheDocument();
    expect(inviteCalls).toBe(1);
  });

  it("team_member_cannot_fetch_invites_or_see_owner_controls_and_can_leave", async () => {
    const team = sampleTeam({ id: "t-team", name: "Core" });
    let me = meWith("u-self", [membership(team, "member")]);
    let meCalls = 0;
    let detailCalls = 0;
    let inviteCalls = 0;
    let removedMember: { teamId: string; userId: string } | null = null;
    let detailAtDelete = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(me);
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(me.teams)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-team`, () => {
        detailCalls += 1;
        return HttpResponse.json(
          sampleTeamDetail({
            team,
            role: "member",
            members: [
              member({ user_id: "u-self", display_name: "Mia Member" }),
              member({ user_id: "u-other", display_name: "Otto Owner", role: "owner" }),
            ],
          }),
        );
      }),
      http.get(`${API_ORIGIN}/api/v1/teams/t-team/invites`, () => {
        inviteCalls += 1;
        return HttpResponse.json([]);
      }),
      http.delete(`${API_ORIGIN}/api/v1/teams/:teamId/members/:userId`, ({ params }) => {
        detailAtDelete = detailCalls;
        removedMember = { teamId: String(params.teamId), userId: String(params.userId) };
        me = meWith("u-self", []);
        return new HttpResponse(null, { status: 204 });
      }),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-team"] });
    await screen.findByRole("heading", { name: "Core" });
    await waitFor(() => expect(detailCalls).toBe(1));
    expect(inviteCalls).toBe(0);
    expect(screen.queryByRole("button", { name: "Invite member" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Rename" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Delete team" })).not.toBeInTheDocument();
    expect(screen.queryByText("Open invites")).not.toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Leave team" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Leave team" }));
    await waitFor(() => expect(removedMember).toEqual({ teamId: "t-team", userId: "u-self" }));
    await screen.findByRole("heading", { name: "Teams" });
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams"));
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(detailCalls).toBe(detailAtDelete);
    expect(inviteCalls).toBe(0);
  });

  function ownerDetailHandlers(refetch: () => Response | Promise<Response>) {
    let detailCalls = 0;
    const calls = () => detailCalls;
    const handlers = [
      meHandler(activeMemberMe()),
      http.get(`${API_ORIGIN}/api/v1/teams/t-1`, () => {
        detailCalls += 1;
        return detailCalls > 1
          ? refetch()
          : HttpResponse.json(
              sampleTeamDetail({ role: "owner", team: sampleTeam({ id: "t-1", name: "Core" }) }),
            );
      }),
      http.get(`${API_ORIGIN}/api/v1/teams/t-1/invites`, () => HttpResponse.json([])),
      http.post(`${API_ORIGIN}/api/v1/teams/t-1/invites`, () =>
        HttpResponse.json({ invite: sampleInvite(), code: "axi_secret" }, { status: 201 }),
      ),
    ];
    return { handlers, calls };
  }

  async function revealInvite(user: ReturnType<typeof userEvent.setup>): Promise<HTMLElement> {
    await user.click(await screen.findByRole("button", { name: "Invite member" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Create invite" }));
    await within(dialog).findByText(/axi_secret/);
    return dialog;
  }

  it("invite_reveal_closes_while_the_team_refetch_is_slow", async () => {
    const { handlers } = ownerDetailHandlers(async () => {
      await delay("infinite");
      return HttpResponse.json({});
    });
    server.use(...handlers);
    renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-1"] });
    const user = userEvent.setup();
    const dialog = await revealInvite(user);
    await user.click(within(dialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("a_failed_team_refetch_keeps_the_invite_reveal_and_reports_the_problem", async () => {
    const { handlers } = ownerDetailHandlers(() =>
      problemResponse(problem("rate_limited", 429, "req-429")),
    );
    server.use(...handlers);
    renderApp({ userManager: makeManager(), initialEntries: ["/teams/t-1"] });
    await revealInvite(userEvent.setup());
    expect(await screen.findByText(/req-429/)).toBeInTheDocument();
    expect(screen.getByText(/axi_secret/)).toBeInTheDocument();
  });

  it("a_team_that_is_gone_replaces_the_cached_page", async () => {
    const { handlers, calls } = ownerDetailHandlers(() =>
      problemResponse(problem("not_found", 404, "req-404")),
    );
    server.use(...handlers);
    const { queryClient } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/teams/t-1"],
    });
    await screen.findByRole("heading", { name: "Core" });
    void queryClient.invalidateQueries({ queryKey: ["teams", "detail", "t-1"] });
    expect(await screen.findByText(/req-404/)).toBeInTheDocument();
    expect(calls()).toBe(2);
    expect(screen.queryByRole("heading", { name: "Core" })).not.toBeInTheDocument();
  });

  it("creating_a_team_opens_it_without_waiting_for_the_list_refetch", async () => {
    let listCalls = 0;
    const created = sampleTeam({ id: "t-9", name: "Platform" });
    server.use(
      meHandler(activeMemberMe()),
      http.get(`${API_ORIGIN}/api/v1/teams`, async () => {
        listCalls += 1;
        if (listCalls > 1) {
          await delay("infinite");
        }
        return HttpResponse.json([]);
      }),
      http.post(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(created, { status: 201 })),
      http.get(`${API_ORIGIN}/api/v1/teams/t-9`, () =>
        HttpResponse.json(sampleTeamDetail({ role: "member", team: created })),
      ),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/teams"] });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Create team" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Team name"), "Platform");
    await user.click(within(dialog).getByRole("button", { name: "Create team" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams/t-9"));
  });
});
