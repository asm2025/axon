import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { delay, http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { components } from "@/api/schema";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  accountDisabledProblem,
  activeAdminMe,
  meHandler,
  ownerlessTeamsHandler,
  problem,
  problemResponse,
  sampleOwnerlessTeam,
  sampleTeam,
  sampleUser,
  sampleUserDetail,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

type Me = components["schemas"]["Me"];
type User = components["schemas"]["User"];
type UserDetail = components["schemas"]["UserDetail"];
type UserPage = components["schemas"]["UserPage"];
type OwnerlessTeam = components["schemas"]["OwnerlessTeam"];
type OwnerlessTeamPage = components["schemas"]["OwnerlessTeamPage"];

const ADMIN_ID = "01950000-0000-7000-8000-000000000001";
const PENDING_ID = "01950000-0000-7000-8000-000000000002";
const ACTIVE_ID = "01950000-0000-7000-8000-000000000003";
const DISABLED_ID = "01950000-0000-7000-8000-000000000004";
const DELETED_ID = "01950000-0000-7000-8000-000000000005";

function signedInUser(): OidcUserLike {
  return {
    access_token: "token-1",
    refresh_token: "refresh-1",
    id_token: "id-1",
    expired: false,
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

function adminMe(): Me {
  const me = activeAdminMe();
  return { ...me, user: { ...me.user, id: ADMIN_ID } };
}

function testUser(overrides: Partial<User> & Pick<User, "id" | "display_name">): User {
  return {
    ...sampleUser(),
    ...overrides,
  };
}

function userPage(items: User[], total: number = items.length): UserPage {
  return { items, page: 1, page_size: 20, total };
}

function ownerlessPage(items: OwnerlessTeam[], total: number = items.length): OwnerlessTeamPage {
  return { items, page: 1, page_size: 20, total };
}

function adminUsersListHandler(items: User[], onRequest?: (url: URL) => void) {
  return http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
    const url = new URL(request.url);
    onRequest?.(url);
    if (url.searchParams.get("page_size") === "1") {
      return HttpResponse.json({
        items: [],
        page: 1,
        page_size: 1,
        total: items.filter((entry) => entry.status === "pending").length,
      });
    }
    return HttpResponse.json(userPage(items, items.length));
  });
}

function rowOf(text: string): HTMLElement {
  const cell = screen
    .getAllByText(text)
    .find((element) => element.closest("tr") !== null && element.closest("[role=dialog]") === null);
  const row = cell?.closest("tr") ?? null;
  if (row === null) {
    throw new Error(`No row for ${text}.`);
  }
  return row;
}

function articleOf(text: string): HTMLElement {
  const cell = screen.getByText(text).closest("article");
  if (cell === null) {
    throw new Error(`No article for ${text}.`);
  }
  return cell;
}

describe("Admin Users page", () => {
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

  it("users_search_status_filter_and_pagination_query_api_and_render_rows", async () => {
    const users = [
      testUser({ id: ADMIN_ID, display_name: "Ada Admin", role: "admin", status: "active" }),
      testUser({ id: PENDING_ID, display_name: "Pat Pending", status: "pending" }),
      testUser({ id: ACTIVE_ID, display_name: "Mia Member", status: "active" }),
      testUser({ id: DISABLED_ID, display_name: "Dan Disabled", status: "disabled" }),
    ];
    const listRequests: URL[] = [];
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        if (url.searchParams.get("page_size") !== "1") {
          listRequests.push(url);
        }
        return HttpResponse.json(userPage(users, 45));
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    expect(await screen.findByText("Pat Pending")).toBeInTheDocument();
    expect(screen.getByText("pending")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "All" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Pending" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Active" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Disabled" })).toBeInTheDocument();

    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Search users"), "ada");
    await waitFor(
      () => {
        const last = listRequests.at(-1);
        expect(last?.searchParams.get("search")).toBe("ada");
      },
      { timeout: 1000 },
    );
    await user.click(screen.getByRole("button", { name: "Pending" }));
    await waitFor(() => {
      const last = listRequests.at(-1);
      expect(last?.searchParams.get("status")).toBe("pending");
      expect(last?.searchParams.get("page")).toBe("1");
    });
    await user.click(screen.getByRole("button", { name: "Next" }));
    await waitFor(() => {
      const last = listRequests.at(-1);
      expect(last?.searchParams.get("page")).toBe("2");
      expect(last?.searchParams.get("status")).toBe("pending");
      expect(last?.searchParams.get("search")).toBe("ada");
      expect(last?.searchParams.get("page_size")).toBe("20");
    });
  });

  it("changing_filter_resets_pagination_to_page_one", async () => {
    const listRequests: URL[] = [];
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        if (url.searchParams.get("page_size") !== "1") {
          listRequests.push(url);
        }
        return HttpResponse.json(userPage([], 45));
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
    );
    renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/users?page=2"],
    });
    await screen.findByRole("heading", { name: "Users" });
    await waitFor(() => expect(listRequests.at(-1)?.searchParams.get("page")).toBe("2"));
    await userEvent.setup().click(screen.getByRole("button", { name: "Pending" }));
    await waitFor(() => {
      const last = listRequests.at(-1);
      expect(last?.searchParams.get("status")).toBe("pending");
      expect(last?.searchParams.get("page")).toBe("1");
    });
  });

  it("pending_user_detail_shows_joined_teams_and_inviter_name_with_unknown_fallback", async () => {
    const pending = testUser({ id: PENDING_ID, display_name: "Pat Pending", status: "pending" });
    const inviter = testUser({
      id: "01950000-0000-7000-8000-000000000009",
      display_name: "Ada Admin",
    });
    const detail: UserDetail = {
      user: pending,
      teams: [
        {
          team: sampleTeam({ id: "t-core", name: "Core platform" }),
          role: "member",
          invited_by: inviter.id,
        },
        {
          team: sampleTeam({ id: "t-infra", name: "Infra" }),
          role: "member",
          invited_by: "u-gone",
        },
        {
          team: sampleTeam({ id: "t-ops", name: "Ops" }),
          role: "member",
          invited_by: "u-error",
        },
      ],
    };
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
      adminUsersListHandler([pending]),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${PENDING_ID}`, () => HttpResponse.json(detail)),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${inviter.id}`, () =>
        HttpResponse.json(sampleUserDetail({ user: inviter, teams: [] })),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/u-gone`, () =>
        problemResponse(problem("not_found", 404, "req-gone"), 404),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/u-error`, () =>
        problemResponse(problem("internal", 500, "req-inviter-err"), 500),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByText("Pat Pending");
    await userEvent
      .setup()
      .click(within(rowOf("Pat Pending")).getByRole("button", { name: "Details" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("Ada Admin")).toBeInTheDocument();
    expect(await within(dialog).findByText("Unknown or removed user")).toBeInTheDocument();
    expect(await within(dialog).findByText("Name could not be loaded")).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent("u-gone");
    expect(dialog).not.toHaveTextContent("u-error");
    expect(dialog).not.toHaveTextContent("Loading…");
    expect(within(dialog).queryByRole("button", { name: "Make member" })).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Make admin" })).not.toBeInTheDocument();
  });

  it("approving_user_invalidates_pending_count_and_disabling_refreshes_ownerless_teams", async () => {
    const users = new Map<string, User>();
    const pending = testUser({ id: PENDING_ID, display_name: "Pat Pending", status: "pending" });
    const active = testUser({ id: ACTIVE_ID, display_name: "Avery Active", status: "active" });
    const disabled = testUser({
      id: DISABLED_ID,
      display_name: "Dan Disabled",
      status: "disabled",
    });
    for (const entry of [pending, active, disabled]) {
      users.set(entry.id, entry);
    }
    const patchCalls: { id: string; body: unknown }[] = [];
    let pendingCountCalls = 0;
    let ownerlessCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        if (url.searchParams.get("page_size") === "1") {
          pendingCountCalls += 1;
          return HttpResponse.json({
            items: [],
            page: 1,
            page_size: 1,
            total: [...users.values()].filter((entry) => entry.status === "pending").length,
          });
        }
        return HttpResponse.json(userPage([...users.values()]));
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () => {
        ownerlessCalls += 1;
        return HttpResponse.json(ownerlessPage([]));
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/users/:id`, ({ params }) => {
        const found = users.get(String(params.id));
        if (found === undefined) {
          return problemResponse(problem("not_found", 404, "req-404"), 404);
        }
        return HttpResponse.json(sampleUserDetail({ user: found, teams: [] }));
      }),
      http.patch(`${API_ORIGIN}/api/v1/admin/users/:id`, async ({ request, params }) => {
        const id = String(params.id);
        const body = (await request.json()) as { status?: User["status"]; role?: User["role"] };
        patchCalls.push({ id, body });
        const found = users.get(id);
        if (found === undefined) {
          return problemResponse(problem("not_found", 404, "req-404"), 404);
        }
        const updated: User = {
          ...found,
          status: body.status ?? found.status,
          role: body.role ?? found.role,
        };
        users.set(id, updated);
        return HttpResponse.json(updated);
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByText("Pat Pending");
    await waitFor(() => expect(pendingCountCalls).toBe(1));
    await waitFor(() => expect(ownerlessCalls).toBe(1));
    const user = userEvent.setup();

    await user.click(within(rowOf("Pat Pending")).getByRole("button", { name: "Details" }));
    let dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect(patchCalls).toContainEqual({ id: PENDING_ID, body: { status: "active" } }),
    );
    await waitFor(() => expect(pendingCountCalls).toBeGreaterThanOrEqual(2));
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await user.click(within(rowOf("Avery Active")).getByRole("button", { name: "Details" }));
    dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Disable user" }));
    const confirm = await screen.findByRole("alertdialog");
    await user.click(within(confirm).getByRole("button", { name: "Disable user" }));
    await waitFor(() =>
      expect(patchCalls).toContainEqual({ id: ACTIVE_ID, body: { status: "disabled" } }),
    );
    await waitFor(() => expect(ownerlessCalls).toBeGreaterThanOrEqual(2));
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await user.click(within(rowOf("Dan Disabled")).getByRole("button", { name: "Details" }));
    dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Re-enable" }));
    await waitFor(() =>
      expect(patchCalls).toContainEqual({ id: DISABLED_ID, body: { status: "active" } }),
    );
  });

  it("admin_demoting_self_refreshes_me_and_leaves_admin_page", async () => {
    const self = testUser({
      id: ADMIN_ID,
      display_name: "Ada Admin",
      role: "admin",
      status: "active",
    });
    let currentMe: Me = adminMe();
    let meCalls = 0;
    let roleBody: unknown = null;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, () => HttpResponse.json(userPage([self]))),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${ADMIN_ID}`, () =>
        HttpResponse.json(sampleUserDetail({ user: self, teams: [] })),
      ),
      http.patch(`${API_ORIGIN}/api/v1/admin/users/${ADMIN_ID}`, async ({ request }) => {
        roleBody = await request.json();
        const updated = { ...self, role: "member" as const };
        currentMe = { ...currentMe, user: { ...currentMe.user, role: "member" } };
        return HttpResponse.json(updated);
      }),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByRole("button", { name: "Details" });
    const user = userEvent.setup();
    await user.click(within(rowOf("Ada Admin")).getByRole("button", { name: "Details" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Make member" }));
    const confirm = await screen.findByRole("alertdialog");
    await user.click(within(confirm).getByRole("button", { name: "Make member" }));
    await waitFor(() => expect(roleBody).toEqual({ role: "member" }));
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));
    await screen.findByRole("heading", { name: "Home" });
    await waitFor(() => expect(router.state.location.pathname).toBe("/"));
    expect(screen.queryByRole("group", { name: "Admin" })).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: /^Users/ })).not.toBeInTheDocument();
  });

  it("admin_disabling_self_lands_on_the_disabled_screen", async () => {
    const self = testUser({
      id: ADMIN_ID,
      display_name: "Ada Admin",
      role: "admin",
      status: "active",
    });
    let disabled = false;
    let meCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        if (disabled) {
          return problemResponse(accountDisabledProblem("req-disabled"), 403);
        }
        return HttpResponse.json(adminMe());
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, () => HttpResponse.json(userPage([self]))),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${ADMIN_ID}`, () =>
        HttpResponse.json(sampleUserDetail({ user: self, teams: [] })),
      ),
      http.patch(`${API_ORIGIN}/api/v1/admin/users/${ADMIN_ID}`, () => {
        disabled = true;
        return HttpResponse.json({ ...self, status: "disabled" });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByRole("button", { name: "Details" });
    const user = userEvent.setup();
    await user.click(within(rowOf("Ada Admin")).getByRole("button", { name: "Details" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Disable user" }));
    const confirm = await screen.findByRole("alertdialog");
    await user.click(within(confirm).getByRole("button", { name: "Disable user" }));
    await screen.findByRole("heading", { name: "Account disabled" });
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));
    expect(screen.queryByTestId("sidebar")).not.toBeInTheDocument();
  });

  it("deleting_a_user_closes_the_detail_without_refetching_it", async () => {
    const target = testUser({ id: DELETED_ID, display_name: "Del User", status: "active" });
    let listCalls = 0;
    let pendingCalls = 0;
    let ownerlessCalls = 0;
    let detailCalls = 0;
    let deleteCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        if (url.searchParams.get("page_size") === "1") {
          pendingCalls += 1;
          return HttpResponse.json({ items: [], page: 1, page_size: 1, total: 0 });
        }
        listCalls += 1;
        return HttpResponse.json(userPage(deleteCalls > 0 ? [] : [target]));
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () => {
        ownerlessCalls += 1;
        return HttpResponse.json(ownerlessPage([]));
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${DELETED_ID}`, () => {
        detailCalls += 1;
        return HttpResponse.json(sampleUserDetail({ user: target, teams: [] }));
      }),
      http.delete(`${API_ORIGIN}/api/v1/admin/users/${DELETED_ID}`, () => {
        deleteCalls += 1;
        return new HttpResponse(null, { status: 204 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByText("Del User");
    await waitFor(() => expect(listCalls).toBe(1));
    await waitFor(() => expect(pendingCalls).toBe(1));
    await waitFor(() => expect(ownerlessCalls).toBe(1));
    const user = userEvent.setup();
    await user.click(within(rowOf("Del User")).getByRole("button", { name: "Details" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Delete user" }));
    const confirm = await screen.findByRole("alertdialog");
    await user.click(within(confirm).getByRole("button", { name: "Delete user" }));
    await waitFor(() => expect(deleteCalls).toBe(1));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await waitFor(() => expect(listCalls).toBeGreaterThanOrEqual(2));
    await waitFor(() => expect(pendingCalls).toBeGreaterThanOrEqual(2));
    await waitFor(() => expect(ownerlessCalls).toBeGreaterThanOrEqual(2));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(detailCalls).toBe(1);
  });

  it("sole_team_owner_delete_names_teams_and_explains_recovery_path", async () => {
    const target = testUser({ id: DELETED_ID, display_name: "Del User", status: "active" });
    const self = testUser({
      id: ADMIN_ID,
      display_name: "Ada Admin",
      role: "admin",
      status: "active",
    });
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      adminUsersListHandler([target, self]),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${DELETED_ID}`, () =>
        HttpResponse.json(
          sampleUserDetail({
            user: target,
            teams: [
              {
                team: sampleTeam({ id: "t-core", name: "Core" }),
                role: "owner",
                invited_by: null,
              },
            ],
          }),
        ),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${ADMIN_ID}`, () =>
        HttpResponse.json(sampleUserDetail({ user: self, teams: [] })),
      ),
      http.delete(`${API_ORIGIN}/api/v1/admin/users/${DELETED_ID}`, () =>
        problemResponse(
          { ...problem("sole_team_owner", 409, "req-sole"), teams: ["t-core", "t-unknown"] },
          409,
        ),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByText("Del User");
    const user = userEvent.setup();
    await user.click(within(rowOf("Del User")).getByRole("button", { name: "Details" }));
    let dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Delete user" }));
    const confirm = await screen.findByRole("alertdialog");
    await user.click(within(confirm).getByRole("button", { name: "Delete user" }));
    const alert = await within(confirm).findByRole("alert");
    expect(alert).toHaveTextContent("sole_team_owner");
    expect(within(confirm).getByText("Core")).toBeInTheDocument();
    const fallback = within(confirm).getByText("t-unknown");
    expect(fallback).toHaveClass("label-mono");
    expect(within(confirm).getByText(/Disable the user, settle these teams/)).toBeInTheDocument();
    expect(within(confirm).getByText(/then delete the user/)).toBeInTheDocument();
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await user.click(within(rowOf("Ada Admin")).getByRole("button", { name: "Details" }));
    dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Ada Admin");
    expect(within(dialog).getByRole("link", { name: "View audit log" })).toHaveClass("ax-touch");
    expect(within(dialog).queryByRole("button", { name: "Delete user" })).not.toBeInTheDocument();
  });

  it("approving_the_last_user_on_page_two_returns_to_page_one", async () => {
    const pending = testUser({ id: PENDING_ID, display_name: "Pat Pending", status: "pending" });
    let approved = false;
    const listRequests: URL[] = [];
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        if (url.searchParams.get("page_size") === "1") {
          return HttpResponse.json({
            items: [],
            page: 1,
            page_size: 1,
            total: approved ? 0 : 1,
          });
        }
        listRequests.push(url);
        const page = Number(url.searchParams.get("page") ?? "1");
        if (approved) {
          return HttpResponse.json(
            page === 1
              ? {
                  items: [
                    testUser({
                      id: PENDING_ID,
                      display_name: "Pat Pending",
                      status: "active",
                    }),
                  ],
                  page: 1,
                  page_size: 20,
                  total: 20,
                }
              : { items: [], page: 2, page_size: 20, total: 20 },
          );
        }
        return HttpResponse.json({
          items: page === 2 ? [pending] : [],
          page,
          page_size: 20,
          total: 21,
        });
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(ownerlessPage([])),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${PENDING_ID}`, () =>
        HttpResponse.json(sampleUserDetail({ user: pending, teams: [] })),
      ),
      http.patch(`${API_ORIGIN}/api/v1/admin/users/${PENDING_ID}`, () => {
        approved = true;
        return HttpResponse.json({ ...pending, status: "active" });
      }),
    );
    renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/users?status=pending&page=2"],
    });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByText("Pat Pending");
    const user = userEvent.setup();
    await user.click(within(rowOf("Pat Pending")).getByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect(listRequests.some((url) => url.searchParams.get("page") === "1")).toBe(true),
    );
    expect(await screen.findByText("active")).toBeInTheDocument();
    expect(screen.getByText("Pat Pending")).toBeInTheDocument();
  });

  it("ownerless_teams_supports_make_owner_remove_owner_and_can_delete_rules", async () => {
    const orphan: OwnerlessTeam = sampleOwnerlessTeam({
      team: sampleTeam({ id: "t-orphan", name: "Orphan" }),
      can_delete: true,
      members: [
        { user_id: "u-owner", display_name: "Old Owner", email: "old@axongw.dev", role: "owner" },
        {
          user_id: "u-active",
          display_name: "Avery Active",
          email: "avery@axongw.dev",
          role: "member",
        },
      ],
    });
    const local: OwnerlessTeam = sampleOwnerlessTeam({
      team: sampleTeam({ id: "t-local", name: "Local" }),
      can_delete: false,
      members: [
        {
          user_id: "u-member",
          display_name: "Only Member",
          email: "only@axongw.dev",
          role: "member",
        },
      ],
    });
    let teams = [orphan, local];
    let ownerlessCalls = 0;
    let meCalls = 0;
    let makeOwnerBody: unknown = null;
    let removedOwner: { teamId: string; userId: string } | null = null;
    let deleteBody: unknown = null;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(adminMe());
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        return HttpResponse.json(
          url.searchParams.get("page_size") === "1"
            ? { items: [], page: 1, page_size: 1, total: 0 }
            : userPage([]),
        );
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () => {
        ownerlessCalls += 1;
        return HttpResponse.json(ownerlessPage(teams));
      }),
      http.post(`${API_ORIGIN}/api/v1/admin/teams/:teamId/owners`, async ({ request, params }) => {
        makeOwnerBody = await request.json();
        teams = teams.map((item) =>
          item.team.id === params.teamId
            ? {
                ...item,
                members: item.members.map((entry) =>
                  entry.user_id === "u-active" ? { ...entry, role: "owner" } : entry,
                ),
              }
            : item,
        );
        return new HttpResponse(null, { status: 204 });
      }),
      http.delete(`${API_ORIGIN}/api/v1/admin/teams/:teamId/owners/:userId`, ({ params }) => {
        removedOwner = { teamId: String(params.teamId), userId: String(params.userId) };
        teams = teams.map((item) =>
          item.team.id === params.teamId
            ? { ...item, members: item.members.filter((entry) => entry.user_id !== params.userId) }
            : item,
        );
        return new HttpResponse(null, { status: 204 });
      }),
      http.delete(`${API_ORIGIN}/api/v1/admin/teams/:teamId`, async ({ request, params }) => {
        deleteBody = await request.json();
        teams = teams.filter((item) => item.team.id !== params.teamId);
        return new HttpResponse(null, { status: 204 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await screen.findByText("Orphan");
    await waitFor(() => expect(ownerlessCalls).toBe(1));
    expect(meCalls).toBe(1);

    let orphanArticle = articleOf("Orphan");
    expect(within(orphanArticle).queryByText("No owner")).not.toBeInTheDocument();
    const localArticle = articleOf("Local");
    expect(within(localArticle).getByText("No owner")).toBeInTheDocument();
    expect(
      within(localArticle).queryByRole("button", { name: "Delete team" }),
    ).not.toBeInTheDocument();
    expect(
      within(localArticle).getByText(
        "The local user of api_key mode owns this team, so only an owner made here can delete it.",
      ),
    ).toBeInTheDocument();

    const user = userEvent.setup();
    const activeRow = within(orphanArticle).getByText("Avery Active").closest("li");
    expect(activeRow).not.toBeNull();
    if (activeRow === null) {
      throw new Error("Active member row is missing.");
    }
    await user.click(within(activeRow).getByRole("button", { name: "Make owner" }));
    await waitFor(() => expect(makeOwnerBody).toEqual({ user_id: "u-active" }));
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));

    orphanArticle = articleOf("Orphan");
    const oldOwnerRow = within(orphanArticle).getByText("Old Owner").closest("li");
    expect(oldOwnerRow).not.toBeNull();
    if (oldOwnerRow === null) {
      throw new Error("Owner row is missing.");
    }
    await user.click(within(oldOwnerRow).getByRole("button", { name: "Remove as owner" }));
    let confirm = await screen.findByRole("alertdialog");
    expect(confirm).toHaveTextContent("Old Owner");
    await user.click(within(confirm).getByRole("button", { name: "Remove as owner" }));
    await waitFor(() => expect(removedOwner).toEqual({ teamId: "t-orphan", userId: "u-owner" }));

    orphanArticle = articleOf("Orphan");
    await user.click(within(orphanArticle).getByRole("button", { name: "Delete team" }));
    confirm = await screen.findByRole("alertdialog");
    const deleteButton = within(confirm).getByRole("button", { name: "Delete team" });
    expect(deleteButton).toBeDisabled();
    await user.type(within(confirm).getByLabelText("Team name"), "Orphan");
    await user.click(deleteButton);
    await waitFor(() => expect(deleteBody).toEqual({ confirm_name: "Orphan" }));
    await waitFor(() => expect(screen.queryByText("Orphan")).not.toBeInTheDocument());
    expect(screen.getByText("Local")).toBeInTheDocument();
  });

  it("ownerless_error_shows_retry_and_refetches", async () => {
    let ownerlessCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(adminMe())),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        const url = new URL(request.url);
        return HttpResponse.json(
          url.searchParams.get("page_size") === "1"
            ? { items: [], page: 1, page_size: 1, total: 0 }
            : userPage([]),
        );
      }),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () => {
        ownerlessCalls += 1;
        if (ownerlessCalls === 1) {
          return problemResponse(problem("service_unavailable", 503, "req-own"), 503);
        }
        return HttpResponse.json(ownerlessPage([]));
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByRole("heading", { name: "Users" });
    await waitFor(() => expect(ownerlessCalls).toBe(1));
    expect(await screen.findByRole("alert")).toHaveTextContent("service_unavailable");
    await userEvent.setup().click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(ownerlessCalls).toBe(2));
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
  });

  it("navigating_to_users_without_a_search_clears_the_search", async () => {
    const requests: URL[] = [];
    server.use(
      meHandler(adminMe()),
      ownerlessTeamsHandler(0),
      adminUsersListHandler([testUser({ id: ACTIVE_ID, display_name: "Avery" })], (url) =>
        requests.push(url),
      ),
    );
    const { router } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/users?search=avery"],
    });
    await screen.findByDisplayValue("avery");
    await userEvent.setup().click(screen.getAllByRole("link", { name: /Users/ })[0] as HTMLElement);
    await waitFor(() => expect(screen.getByLabelText("Search users")).toHaveValue(""));
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(router.state.location.search).toBe("");
  });

  it("a_user_removed_since_the_list_loaded_shows_not_found_after_an_inviter_lookup", async () => {
    const gone = problemResponse(problem("not_found", 404, "req-gone"));
    server.use(
      meHandler(adminMe()),
      ownerlessTeamsHandler(0),
      adminUsersListHandler([
        testUser({ id: ACTIVE_ID, display_name: "Avery" }),
        testUser({ id: DELETED_ID, display_name: "Xen" }),
      ]),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${ACTIVE_ID}`, () =>
        HttpResponse.json(
          sampleUserDetail({
            user: testUser({ id: ACTIVE_ID, display_name: "Avery" }),
            teams: [{ team: sampleTeam(), role: "member", invited_by: DELETED_ID }],
          }),
        ),
      ),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${DELETED_ID}`, () => gone.clone()),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByText("Xen");
    const user = userEvent.setup();
    await user.click(within(rowOf("Avery")).getByRole("button", { name: "Details" }));
    expect(await screen.findByText("Unknown or removed user")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await user.click(within(rowOf("Xen")).getByRole("button", { name: "Details" }));
    expect(await screen.findByText(/req-gone/)).toBeInTheDocument();
  });

  it("a_failed_or_slow_detail_refetch_keeps_the_user_detail_usable", async () => {
    let detailCalls = 0;
    server.use(
      meHandler(adminMe()),
      ownerlessTeamsHandler(0),
      adminUsersListHandler([testUser({ id: ACTIVE_ID, display_name: "Avery" })]),
      http.get(`${API_ORIGIN}/api/v1/admin/users/${ACTIVE_ID}`, async () => {
        detailCalls += 1;
        if (detailCalls === 2) {
          return problemResponse(problem("rate_limited", 429, "req-429"));
        }
        if (detailCalls > 2) {
          await delay("infinite");
        }
        return HttpResponse.json(
          sampleUserDetail({
            user: testUser({ id: ACTIVE_ID, display_name: "Avery", role: "member" }),
            teams: [],
          }),
        );
      }),
      http.patch(`${API_ORIGIN}/api/v1/admin/users/${ACTIVE_ID}`, () =>
        HttpResponse.json(testUser({ id: ACTIVE_ID, display_name: "Avery", role: "admin" })),
      ),
    );
    const { queryClient } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/users"],
    });
    await screen.findByText("Avery");
    const user = userEvent.setup();
    await user.click(within(rowOf("Avery")).getByRole("button", { name: "Details" }));
    await screen.findByRole("button", { name: "Make admin" });
    void queryClient.invalidateQueries({ queryKey: ["admin", "users", "detail", ACTIVE_ID] });
    expect(await screen.findByText(/req-429/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Make admin" }));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Make admin" }),
    );
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    await user.click(screen.getByRole("button", { name: "Disable user" }));
    const next = await screen.findByRole("alertdialog");
    expect(within(next).getByRole("button", { name: "Disable user" })).toBeEnabled();
  });

  it("make_owner_marks_only_the_team_it_was_clicked_in", async () => {
    const shared = {
      user_id: ACTIVE_ID,
      display_name: "Avery",
      email: "avery@axongw.dev",
      role: "member" as const,
    };
    server.use(
      meHandler(adminMe()),
      adminUsersListHandler([]),
      http.get(`${API_ORIGIN}/api/v1/admin/teams/ownerless`, () =>
        HttpResponse.json(
          ownerlessPage([
            sampleOwnerlessTeam({
              team: sampleTeam({ id: "t-1", name: "One" }),
              members: [shared],
            }),
            sampleOwnerlessTeam({
              team: sampleTeam({ id: "t-2", name: "Two" }),
              members: [shared],
            }),
          ]),
        ),
      ),
      http.post(`${API_ORIGIN}/api/v1/admin/teams/t-1/owners`, async () => {
        await delay("infinite");
        return new HttpResponse(null, { status: 204 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/users"] });
    await screen.findByText("One");
    await userEvent
      .setup()
      .click(within(articleOf("One")).getByRole("button", { name: "Make owner" }));
    expect(await within(articleOf("One")).findByRole("button", { name: "Saving…" })).toBeDisabled();
    expect(within(articleOf("Two")).getByRole("button", { name: "Make owner" })).toBeEnabled();
  });
});
