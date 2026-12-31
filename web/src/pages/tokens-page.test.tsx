import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { delay, http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { components } from "@/api/schema";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  activeMemberMe,
  meHandler,
  problem,
  problemResponse,
  sampleTeam,
  sampleTeamMembership,
  sampleToken,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

type Token = components["schemas"]["Token"];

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

function tokensResponse(tokens: Token[]) {
  return http.get(`${API_ORIGIN}/api/v1/tokens`, () => HttpResponse.json(tokens));
}

describe("Tokens page", () => {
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

  it("tokens_list_renders_masked_prefix_without_trailing_chars_and_tabular_dates", async () => {
    const future = new Date(Date.now() + 30 * 24 * 60 * 60 * 1000).toISOString();
    const expired = new Date(Date.now() - 24 * 60 * 60 * 1000).toISOString();
    server.use(
      meHandler(activeMemberMe()),
      tokensResponse([
        sampleToken({
          id: "tok-active",
          name: "ci-runner",
          prefix: "axk_1a2b3c4d",
          expires_at: future,
          last_used_at: "2026-12-20T08:30:00Z",
        }),
        sampleToken({
          id: "tok-never",
          name: "laptop",
          prefix: "axk_9z8y7x6w",
          expires_at: null,
          last_used_at: null,
        }),
        sampleToken({
          id: "tok-expired",
          name: "old-token",
          prefix: "axk_expired1",
          expires_at: expired,
          last_used_at: expired,
        }),
      ]),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    const masked = await screen.findByText("axk_1a2b3c4d••••");
    expect(masked).toHaveClass("label-mono");
    expect(masked.textContent).toBe("axk_1a2b3c4d••••");
    expect(screen.getAllByText("Never").length).toBe(2);
    expect(screen.getByText("Expired")).toBeInTheDocument();
  });

  it("create_token_shows_plain_secret_once_with_warning_and_refreshes_list", async () => {
    let postBody: unknown = null;
    let getCalls = 0;
    const secret = `axk_${"s".repeat(43)}`;
    const initial = [sampleToken({ id: "tok-1", name: "existing" })];
    const created = sampleToken({ id: "tok-new", name: "ci-runner", prefix: "axk_new12345" });
    server.use(
      meHandler(activeMemberMe()),
      http.get(`${API_ORIGIN}/api/v1/tokens`, () => {
        getCalls += 1;
        return HttpResponse.json(getCalls === 1 ? initial : [...initial, created]);
      }),
      http.post(`${API_ORIGIN}/api/v1/tokens`, async ({ request }) => {
        postBody = await request.json();
        return HttpResponse.json({ token: created, secret }, { status: 201 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Name"), "  ci-runner  ");
    await user.selectOptions(within(dialog).getByLabelText("Expiry"), "30d");
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));

    await waitFor(() => expect(postBody).not.toBeNull());
    const body = postBody as { name: string; expires_at?: string };
    expect(body.name).toBe("ci-runner");
    expect(body.expires_at).toBeDefined();
    expect(Date.parse(body.expires_at ?? "")).toBeGreaterThan(Date.now());

    expect(await within(dialog).findByText(secret)).toBeInTheDocument();
    expect(within(dialog).getByText(/will not be shown again/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Copy" })).toBeInTheDocument();
    await waitFor(() => expect(getCalls).toBeGreaterThanOrEqual(2));
  });

  it("closing_token_reveal_clears_secret_from_dom_storage_and_caches", async () => {
    const secret = `axk_${"z".repeat(43)}`;
    const created = sampleToken({ id: "tok-new", name: "ci-runner", prefix: "axk_new12345" });
    server.use(
      meHandler(activeMemberMe()),
      tokensResponse([]),
      http.post(`${API_ORIGIN}/api/v1/tokens`, () =>
        HttpResponse.json({ token: created, secret }, { status: 201 }),
      ),
    );
    const { queryClient } = renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Name"), "ci-runner");
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));
    expect(await within(dialog).findByText(secret)).toBeInTheDocument();

    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(within(screen.getByRole("dialog")).getByText(secret)).toBeInTheDocument();

    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(document.body.textContent).not.toContain(secret);
    expect(JSON.stringify(window.localStorage)).not.toContain(secret);
    expect(JSON.stringify(window.sessionStorage)).not.toContain(secret);
    const queryState = queryClient
      .getQueryCache()
      .getAll()
      .map((query) => ({ key: query.queryKey, state: query.state.data }));
    expect(JSON.stringify(queryState)).not.toContain(secret);
    const mutations = queryClient
      .getMutationCache()
      .getAll()
      .map((mutation) => mutation.state);
    expect(JSON.stringify(mutations)).not.toContain(secret);

    await user.click(await screen.findByRole("button", { name: "Create token" }));
    const secondDialog = await screen.findByRole("dialog");
    await user.type(within(secondDialog).getByLabelText("Name"), "ci-runner");
    await user.click(within(secondDialog).getByRole("button", { name: "Create token" }));
    expect(await within(secondDialog).findByText(secret)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(document.body.textContent).not.toContain(secret);
    expect(JSON.stringify(window.localStorage)).not.toContain(secret);
    expect(JSON.stringify(window.sessionStorage)).not.toContain(secret);
    expect(
      JSON.stringify(
        queryClient
          .getQueryCache()
          .getAll()
          .map((query) => ({ key: query.queryKey, data: query.state.data })),
      ),
    ).not.toContain(secret);
    expect(
      JSON.stringify(
        queryClient
          .getMutationCache()
          .getAll()
          .map((mutation) => mutation.state),
      ),
    ).not.toContain(secret);
  });

  it("create_token_custom_expiry_rejects_past_date_and_shows_token_limit_error", async () => {
    let postCalls = 0;
    server.use(
      meHandler(activeMemberMe()),
      tokensResponse([]),
      http.post(`${API_ORIGIN}/api/v1/tokens`, () => {
        postCalls += 1;
        return problemResponse(problem("token_limit_reached", 409, "req-limit"), 409);
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Name"), "ci-runner");
    await user.selectOptions(within(dialog).getByLabelText("Expiry"), "custom");
    const customInput = within(dialog).getByLabelText("Custom expiry");
    await user.type(customInput, "2020-01-01T10:00");
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));
    expect(await within(dialog).findByText("Choose a time in the future.")).toBeInTheDocument();
    expect(postCalls).toBe(0);

    await user.clear(customInput);
    await user.type(customInput, "2030-01-01T10:00");
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("token_limit_reached");
    expect(alert).toHaveTextContent("You have reached the limit of gateway tokens.");
  });

  it("revoke_token_confirms_and_deletes", async () => {
    let deletedId: string | null = null;
    let tokens = [
      sampleToken({ id: "tok-1", name: "ci-runner", prefix: "axk_1a2b3c4d" }),
      sampleToken({ id: "tok-2", name: "laptop", prefix: "axk_9z8y7x6w" }),
    ];
    server.use(
      meHandler(activeMemberMe()),
      http.get(`${API_ORIGIN}/api/v1/tokens`, () => HttpResponse.json(tokens)),
      http.delete(`${API_ORIGIN}/api/v1/tokens/:id`, ({ params }) => {
        deletedId = String(params.id);
        tokens = tokens.filter((token) => token.id !== params.id);
        return new HttpResponse(null, { status: 204 });
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    const row = (await screen.findByText("ci-runner")).closest("tr");
    expect(row).not.toBeNull();
    if (row === null) {
      throw new Error("Token row is missing.");
    }
    const user = userEvent.setup();
    await user.click(within(row).getByRole("button", { name: "Revoke" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("ci-runner");
    expect(dialog).toHaveTextContent("axk_1a2b3c4d••••");
    await user.click(within(dialog).getByRole("button", { name: "Revoke" }));
    await waitFor(() => expect(deletedId).toBe("tok-1"));
    await waitFor(() => expect(screen.queryByText("ci-runner")).not.toBeInTheDocument());
    expect(screen.getByText("laptop")).toBeInTheDocument();
  });

  it("token_dialogs_do_not_wait_for_the_list_refetch", async () => {
    let getCalls = 0;
    const first = sampleToken({ id: "tok-1", name: "first" });
    const second = sampleToken({ id: "tok-2", name: "second" });
    server.use(
      meHandler(activeMemberMe()),
      http.get(`${API_ORIGIN}/api/v1/tokens`, async () => {
        getCalls += 1;
        if (getCalls > 1) {
          await delay("infinite");
        }
        return HttpResponse.json([first, second]);
      }),
      http.post(`${API_ORIGIN}/api/v1/tokens`, () =>
        HttpResponse.json({ token: first, secret: "axk_secret" }, { status: 201 }),
      ),
      http.delete(
        `${API_ORIGIN}/api/v1/tokens/tok-1`,
        () => new HttpResponse(null, { status: 204 }),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    const user = userEvent.setup();
    await screen.findByText("first");
    await user.click(screen.getByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Name"), "ci");
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));
    await within(dialog).findByText("axk_secret");
    await user.click(within(dialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    const revokeButtons = screen.getAllByRole("button", { name: "Revoke" });
    await user.click(revokeButtons[0] as HTMLElement);
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Revoke" }),
    );
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    await user.click(revokeButtons[1] as HTMLElement);
    const next = await screen.findByRole("alertdialog");
    expect(within(next).getByRole("button", { name: "Revoke" })).toBeEnabled();
  });

  it("tokens_list_shows_personal_and_team_owners", async () => {
    server.use(
      meHandler(activeMemberMe()),
      tokensResponse([
        sampleToken({ id: "tok-personal", name: "laptop", team_id: null, team_name: null }),
        sampleToken({
          id: "tok-team",
          name: "ci",
          team_id: "01950000-0000-7000-8000-000000000011",
          team_name: "Core platform",
        }),
      ]),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    expect(await screen.findByRole("columnheader", { name: "Owner" })).toBeInTheDocument();
    const personalRow = screen.getByText("laptop").closest("tr");
    const teamRow = screen.getByText("ci").closest("tr");
    expect(personalRow).not.toBeNull();
    expect(teamRow).not.toBeNull();
    if (personalRow === null || teamRow === null) {
      throw new Error("Token rows are missing.");
    }
    expect(within(personalRow).getByText("Personal")).toBeInTheDocument();
    expect(within(teamRow).getByText("Core platform")).toBeInTheDocument();
  });

  it("create_token_defaults_to_personal_and_submits_selected_team", async () => {
    const coreA = sampleTeamMembership({
      team: sampleTeam({ id: "01950000-0000-7000-8000-000000000011", name: "Core" }),
    });
    const coreB = sampleTeamMembership({
      team: sampleTeam({ id: "01950000-0000-7000-8000-000000000022", name: "Core" }),
    });
    const platform = sampleTeamMembership({
      team: sampleTeam({ id: "01950000-0000-7000-8000-000000000033", name: "Platform" }),
    });
    const posts: Record<string, unknown>[] = [];
    const secret = `axk_${"t".repeat(43)}`;
    server.use(
      meHandler({ ...activeMemberMe(), teams: [coreA, coreB, platform] }),
      tokensResponse([]),
      http.post(`${API_ORIGIN}/api/v1/tokens`, async ({ request }) => {
        const body = (await request.json()) as Record<string, unknown>;
        posts.push(body);
        const teamId = typeof body.team_id === "string" ? body.team_id : null;
        return HttpResponse.json(
          {
            token: sampleToken({
              id: `tok-${posts.length}`,
              name: "ci",
              team_id: teamId,
              team_name: teamId === coreA.team.id ? "Core" : null,
            }),
            secret,
          },
          { status: 201 },
        );
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    const owner = within(dialog).getByLabelText("Owner") as HTMLSelectElement;
    expect(owner).toHaveValue("");
    const optionLabels = within(owner)
      .getAllByRole("option")
      .map((option) => option.textContent);
    expect(optionLabels).toContain("Personal");
    expect(optionLabels).toContain("00000011 · Core");
    expect(optionLabels).toContain("00000022 · Core");
    expect(optionLabels).toContain("Platform");
    await user.type(within(dialog).getByLabelText("Name"), "ci");
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));
    await waitFor(() => expect(posts).toHaveLength(1));
    expect(posts[0]).not.toHaveProperty("team_id");
    expect(await within(dialog).findByText(secret)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await user.click(screen.getByRole("button", { name: "Create token" }));
    const secondDialog = await screen.findByRole("dialog");
    expect(within(secondDialog).getByLabelText("Owner")).toHaveValue("");
    await user.type(within(secondDialog).getByLabelText("Name"), "team-ci");
    await user.selectOptions(within(secondDialog).getByLabelText("Owner"), coreA.team.id);
    await user.click(within(secondDialog).getByRole("button", { name: "Create token" }));
    await waitFor(() => expect(posts).toHaveLength(2));
    expect(posts[1]?.team_id).toBe(coreA.team.id);
    expect(await within(secondDialog).findByText(secret)).toBeInTheDocument();
    await user.click(within(secondDialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await user.click(screen.getByRole("button", { name: "Create token" }));
    const thirdDialog = await screen.findByRole("dialog");
    expect(within(thirdDialog).getByLabelText("Owner")).toHaveValue("");
  });

  it("create_token_offers_a_team_joined_in_another_client", async () => {
    const team = sampleTeamMembership({
      team: sampleTeam({ id: "01950000-0000-7000-8000-000000000055", name: "Joined elsewhere" }),
    });
    let joined = false;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () =>
        HttpResponse.json({ ...activeMemberMe(), teams: joined ? [team] : [] }),
      ),
      tokensResponse([]),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    joined = true;
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    expect(
      await within(dialog).findByRole("option", { name: "Joined elsewhere" }),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText("Owner")).toHaveValue("");
  });

  it("create_token_refreshes_me_when_selected_team_returns_404", async () => {
    const team = sampleTeamMembership({
      team: sampleTeam({ id: "01950000-0000-7000-8000-000000000044", name: "Gone team" }),
    });
    const meWithTeam = { ...activeMemberMe(), teams: [team] };
    let removed = false;
    const posts: Record<string, unknown>[] = [];
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () =>
        HttpResponse.json(removed ? activeMemberMe() : meWithTeam),
      ),
      http.get(`${API_ORIGIN}/api/v1/tokens`, () => {
        return HttpResponse.json(
          !removed
            ? [
                sampleToken({
                  id: "tok-gone",
                  name: "gone-team-token",
                  team_id: team.team.id,
                  team_name: team.team.name,
                }),
              ]
            : [],
        );
      }),
      http.post(`${API_ORIGIN}/api/v1/tokens`, async ({ request }) => {
        const body = (await request.json()) as Record<string, unknown>;
        posts.push(body);
        if (body.team_id !== undefined) {
          removed = true;
          return problemResponse(problem("not_found", 404, "req-team-gone"), 404);
        }
        return HttpResponse.json(
          {
            token: sampleToken({ id: "tok-personal", name: "team-ci" }),
            secret: `axk_${"p".repeat(43)}`,
          },
          { status: 201 },
        );
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    expect(await screen.findByText("gone-team-token")).toBeInTheDocument();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Name"), "team-ci");
    await user.selectOptions(within(dialog).getByLabelText("Owner"), team.team.id);
    await user.click(within(dialog).getByRole("button", { name: "Create token" }));

    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("not_found");
    await waitFor(() => expect(within(dialog).getByLabelText("Owner")).toHaveValue(""));
    await waitFor(() => expect(screen.queryByText("gone-team-token")).not.toBeInTheDocument());

    await user.click(within(dialog).getByRole("button", { name: "Create token" }));
    await waitFor(() => expect(posts).toHaveLength(2));
    expect(posts[1]).not.toHaveProperty("team_id");
  });
});
