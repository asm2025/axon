import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { onlineManager, focusManager } from "@tanstack/react-query";
import { delay, http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { components } from "@/api/schema";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  activeMemberMe,
  meHandler,
  oidcBootstrap,
  pendingMe,
  problem,
  problemResponse,
  sampleTeamDetail,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

type Me = components["schemas"]["Me"];
type Team = components["schemas"]["Team"];
type TeamMembership = components["schemas"]["TeamMembership"];

const FUTURE = new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString();

function signedInUser(overrides: Partial<OidcUserLike> = {}): OidcUserLike {
  return {
    access_token: "token-1",
    refresh_token: "refresh-1",
    id_token: "id-1",
    expired: false,
    ...overrides,
  };
}

function errorResponseLike(error: string, state: unknown): Error {
  return Object.assign(new Error(error), { name: "ErrorResponse", error, state });
}

function makeManager(
  options: {
    getUser?: OidcUserManagerLike["getUser"];
    signinRedirectCallback?: OidcUserManagerLike["signinRedirectCallback"];
  } = {},
) {
  return {
    getUser: vi.fn<OidcUserManagerLike["getUser"]>(options.getUser ?? (async () => signedInUser())),
    signinRedirect: vi.fn<OidcUserManagerLike["signinRedirect"]>(async () => undefined),
    signinRedirectCallback: vi.fn<OidcUserManagerLike["signinRedirectCallback"]>(
      options.signinRedirectCallback ??
        (async () => {
          throw new Error("signinRedirectCallback was not configured");
        }),
    ),
    signinSilent: vi.fn<OidcUserManagerLike["signinSilent"]>(async () => null),
    revokeTokens: vi.fn<OidcUserManagerLike["revokeTokens"]>(async () => undefined),
    removeUser: vi.fn<OidcUserManagerLike["removeUser"]>(async () => undefined),
    signoutRedirect: vi.fn<OidcUserManagerLike["signoutRedirect"]>(async () => undefined),
  };
}

function team(id: string, name: string): Team {
  return { id, name, created_at: "2026-01-01T00:00:00Z" };
}

function membership(entry: Team, role: "owner" | "member" = "member"): TeamMembership {
  return { team: entry, role, invited_by: null };
}

function activeWith(teams: TeamMembership[]): Me {
  return { ...activeMemberMe(), teams };
}

function pendingWith(teams: TeamMembership[]): Me {
  return { ...pendingMe(), teams };
}

function previewHandler(onCode?: (code: string) => void) {
  return http.post(`${API_ORIGIN}/api/v1/invites/inspect`, async ({ request }) => {
    const body = (await request.json()) as { code: string };
    onCode?.(body.code);
    return HttpResponse.json({
      team_id: `t-${body.code}`,
      team_name:
        body.code === "axi_one"
          ? "One"
          : body.code === "axi_two"
            ? "Two"
            : body.code === "axi_pasted"
              ? "Beta"
              : body.code === "axi_teams"
                ? "Gamma"
                : body.code === "axi_used"
                  ? "Used team"
                  : "Alpha",
      expires_at: FUTURE,
    });
  });
}

function assertNoCodeInCaches(
  queryClient: ReturnType<typeof renderApp>["queryClient"],
  code: string,
): void {
  const queryEntries = queryClient
    .getQueryCache()
    .getAll()
    .map((query) => ({
      key: query.queryKey,
      data: query.state.data,
      error: query.state.error,
    }));
  expect(JSON.stringify(queryEntries)).not.toContain(code);
  const mutationEntries = queryClient
    .getMutationCache()
    .getAll()
    .map((mutation) => ({
      variables: mutation.state.variables,
      data: mutation.state.data,
      error: mutation.state.error,
    }));
  expect(JSON.stringify(mutationEntries)).not.toContain(code);
}

describe("Invite redemption", () => {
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
    focusManager.setFocused(undefined);
    onlineManager.setOnline(true);
  });

  afterAll(() => {
    server.close();
  });

  it("signed_out_new_user_opens_invite_signs_in_redeems_sees_team_on_pending_then_enters_shell_after_approval", async () => {
    const alpha = team("t-alpha", "Alpha");
    for (const [env, scheme] of [
      ["development", "io.github.asm2025.axon.dev"],
      ["qa", "io.github.asm2025.axon.qa"],
      ["production", "io.github.asm2025.axon"],
    ] as const) {
      server.use(meHandler(pendingWith([])), previewHandler());
      const envRender = renderApp({
        bootstrap: oidcBootstrap(env),
        userManager: makeManager(),
        initialEntries: [`/invite#axi_${env}`],
      });
      const link = await screen.findByRole("link", { name: "Open in the app" });
      expect(link).toHaveAttribute("href", `${scheme}:/invite/axi_${env}`);
      envRender.unmount();
    }

    let currentMe = pendingWith([]);
    let inspectCalls = 0;
    let redeemBody: unknown = null;
    let meCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
      http.post(`${API_ORIGIN}/api/v1/invites/inspect`, () => {
        inspectCalls += 1;
        return HttpResponse.json({ team_id: "t-alpha", team_name: "Alpha", expires_at: FUTURE });
      }),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, async ({ request }) => {
        redeemBody = await request.json();
        currentMe = pendingWith([membership(alpha)]);
        return HttpResponse.json(membership(alpha));
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
    );
    const manager = makeManager({
      signinRedirectCallback: vi
        .fn<OidcUserManagerLike["signinRedirectCallback"]>()
        .mockRejectedValueOnce(
          errorResponseLike("login_required", {
            returnTo: "/invite#axi_newuser123",
            silentAttempt: true,
          }),
        )
        .mockResolvedValue(signedInUser({ state: { returnTo: "/invite#axi_newuser123" } })),
    });
    const { router } = renderApp({
      userManager: manager,
      initialEntries: ["/auth/callback?error=login_required&state=s1"],
    });
    await screen.findByRole("heading", { name: "Sign in to axon" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() =>
      expect(manager.signinRedirect).toHaveBeenCalledWith({
        state: { returnTo: "/invite#axi_newuser123" },
      }),
    );

    await act(async () => {
      await router.navigate("/auth/callback?code=ok&state=s2");
    });
    expect(await screen.findByText("Alpha")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/invite");
    expect(router.state.location.hash).toBe("#axi_newuser123");
    expect(screen.queryByRole("heading", { name: "Waiting for approval" })).not.toBeInTheDocument();
    expect(inspectCalls).toBe(1);
    const appLink = screen.getByRole("link", { name: "Open in the app" });
    expect(appLink).toHaveAttribute("href", "io.github.asm2025.axon.dev:/invite/axi_newuser123");

    await user.click(screen.getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(redeemBody).toEqual({ code: "axi_newuser123" }));
    await screen.findByRole("heading", { name: "Waiting for approval" });
    expect(router.state.location.pathname).toBe("/pending");
    expect(screen.getByText("Alpha")).toBeInTheDocument();
    expect(meCalls).toBeGreaterThanOrEqual(2);

    currentMe = activeWith([membership(alpha)]);
    await user.click(screen.getByRole("button", { name: "Check status" }));
    await screen.findByRole("heading", { name: "Home" });
    expect(router.state.location.pathname).toBe("/");
    await act(async () => {
      await router.navigate("/teams");
    });
    await screen.findByRole("heading", { name: "Teams" });
    expect(await screen.findByText("Alpha")).toBeInTheDocument();
  });

  it("active_user_joins_from_invite_page_without_inspecting_a_used_code", async () => {
    const alpha = team("t-alpha", "Alpha");
    let currentMe = activeWith([]);
    let inspectCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(currentMe)),
      previewHandler(() => {
        inspectCalls += 1;
      }),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, () => {
        currentMe = activeWith([membership(alpha)]);
        return HttpResponse.json(membership(alpha));
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-alpha`, () =>
        HttpResponse.json(sampleTeamDetail({ team: alpha, role: "member", members: [] })),
      ),
    );
    const { router } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite#axi_active"],
    });
    expect(await screen.findByText("Alpha")).toBeInTheDocument();
    const seen = { loading: 0, alert: 0 };
    const observer = new MutationObserver(() => {
      if (document.body.textContent?.includes("Checking your session…")) {
        seen.loading += 1;
      }
      if (document.querySelector('[role="alert"]') !== null) {
        seen.alert += 1;
      }
    });
    observer.observe(document.body, { subtree: true, childList: true, characterData: true });

    await userEvent.setup().click(screen.getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams/t-alpha"));
    await screen.findByRole("heading", { name: "Alpha" });
    observer.disconnect();
    expect(inspectCalls).toBe(1);
    expect(seen).toEqual({ loading: 0, alert: 0 });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("invite_page_inspects_once_in_strict_mode", async () => {
    let inspectCalls = 0;
    server.use(
      meHandler(activeWith([])),
      previewHandler(() => {
        inspectCalls += 1;
      }),
    );
    renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite#axi_strict"],
      strict: true,
    });
    expect(await screen.findByText("Alpha")).toBeInTheDocument();
    expect(inspectCalls).toBe(1);
  });

  it("invite_page_inspects_once_across_window_focus_and_reconnect", async () => {
    let inspectCalls = 0;
    server.use(
      meHandler(activeWith([])),
      previewHandler(() => {
        inspectCalls += 1;
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/invite#axi_focus"] });
    expect(await screen.findByText("Alpha")).toBeInTheDocument();
    expect(inspectCalls).toBe(1);
    await act(async () => {
      focusManager.setFocused(false);
      focusManager.setFocused(true);
      onlineManager.setOnline(false);
      onlineManager.setOnline(true);
      window.dispatchEvent(new Event("focus"));
      window.dispatchEvent(new Event("online"));
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(inspectCalls).toBe(1);
  });

  it("invite_page_shows_the_new_team_when_the_code_in_the_url_changes", async () => {
    let inspectCalls = 0;
    server.use(
      meHandler(activeWith([])),
      previewHandler(() => {
        inspectCalls += 1;
      }),
    );
    const { router } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite#axi_one"],
    });
    expect(await screen.findByText("One")).toBeInTheDocument();
    await act(async () => {
      await router.navigate("/invite#axi_two");
    });
    expect(await screen.findByText("Two")).toBeInTheDocument();
    expect(screen.queryByText("One")).not.toBeInTheDocument();
    expect(inspectCalls).toBe(2);
  });

  it("invite_code_never_enters_the_tanstack_caches", async () => {
    const target = team("t-target", "Target");
    const dialogTeam = team("t-dialog", "Dialog team");
    const codeA = "axi_invitecache";
    const codeB = "axi_dialogcache";
    let currentMe = activeWith([]);
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(currentMe)),
      http.post(`${API_ORIGIN}/api/v1/invites/inspect`, async ({ request }) => {
        const body = (await request.json()) as { code: string };
        const name = body.code === codeA ? "Target" : "Dialog team";
        const id = body.code === codeA ? "t-target" : "t-dialog";
        return HttpResponse.json({ team_id: id, team_name: name, expires_at: FUTURE });
      }),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, async ({ request }) => {
        const body = (await request.json()) as { code: string };
        const joined = body.code === codeA ? target : dialogTeam;
        const next = membership(joined);
        currentMe = activeWith([next]);
        return HttpResponse.json(next);
      }),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
      http.get(`${API_ORIGIN}/api/v1/teams/t-target`, () =>
        HttpResponse.json(sampleTeamDetail({ team: target, role: "member", members: [] })),
      ),
      http.get(`${API_ORIGIN}/api/v1/teams/t-dialog`, () =>
        HttpResponse.json(sampleTeamDetail({ team: dialogTeam, role: "member", members: [] })),
      ),
    );
    const first = renderApp({
      userManager: makeManager(),
      initialEntries: [`/invite#${codeA}`],
    });
    expect(await screen.findByText("Target")).toBeInTheDocument();
    assertNoCodeInCaches(first.queryClient, codeA);
    await userEvent.setup().click(screen.getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(first.router.state.location.pathname).toBe("/teams/t-target"));
    await screen.findByRole("heading", { name: "Target" });
    assertNoCodeInCaches(first.queryClient, codeA);
    first.unmount();

    const second = renderApp({ userManager: makeManager(), initialEntries: ["/teams"] });
    await screen.findByRole("heading", { name: "Teams" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Join with invite" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(
      within(dialog).getByLabelText("Invite link or code"),
      `https://axongw.local:44415/invite#${codeB}`,
    );
    await user.click(within(dialog).getByRole("button", { name: "Check invite" }));
    expect(await within(dialog).findByText("Dialog team")).toBeInTheDocument();
    assertNoCodeInCaches(second.queryClient, codeB);
    await user.click(within(dialog).getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(second.router.state.location.pathname).toBe("/teams/t-dialog"));
    await screen.findByRole("heading", { name: "Dialog team" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    assertNoCodeInCaches(second.queryClient, codeB);
  });

  it("pending_user_redeems_pasted_invite_link_from_pending_screen", async () => {
    const beta = team("t-beta", "Beta");
    let currentMe = pendingWith([]);
    let meCalls = 0;
    let inspectBody: unknown = null;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
      http.post(`${API_ORIGIN}/api/v1/invites/inspect`, async ({ request }) => {
        inspectBody = await request.json();
        return HttpResponse.json({ team_id: "t-beta", team_name: "Beta", expires_at: FUTURE });
      }),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, () => {
        currentMe = pendingWith([membership(beta)]);
        return HttpResponse.json(membership(beta));
      }),
    );
    const { router } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/pending"],
    });
    await screen.findByRole("heading", { name: "Waiting for approval" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "I have an invite" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(
      within(dialog).getByLabelText("Invite link or code"),
      "https://axongw.local:44415/invite#axi_pasted",
    );
    await user.click(within(dialog).getByRole("button", { name: "Check invite" }));
    expect(await within(dialog).findByText("Beta")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(inspectBody).toEqual({ code: "axi_pasted" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await waitFor(() => expect(meCalls).toBeGreaterThanOrEqual(2));
    expect(router.state.location.pathname).toBe("/pending");
    expect(await screen.findByText("Beta")).toBeInTheDocument();
    expect(await screen.findByText("You joined Beta.")).toBeInTheDocument();
  });

  it("active_user_joins_with_invite_from_teams_page", async () => {
    const gamma = team("t-gamma", "Gamma");
    let currentMe = activeWith([]);
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(currentMe)),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
      previewHandler(),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, () => {
        currentMe = activeWith([membership(gamma)]);
        return HttpResponse.json(membership(gamma));
      }),
      http.get(`${API_ORIGIN}/api/v1/teams/t-gamma`, () =>
        HttpResponse.json(sampleTeamDetail({ team: gamma, role: "member", members: [] })),
      ),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/teams"] });
    await screen.findByRole("heading", { name: "Teams" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Join with invite" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Invite link or code"), "axi_teams");
    await user.click(within(dialog).getByRole("button", { name: "Check invite" }));
    expect(await within(dialog).findByText("Gamma")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams/t-gamma"));
    expect(await screen.findByRole("heading", { name: "Gamma" })).toBeInTheDocument();
  });

  it("invite_page_handles_invalid_code_and_already_member_conflict", async () => {
    server.use(
      meHandler(activeWith([])),
      http.post(`${API_ORIGIN}/api/v1/invites/inspect`, () =>
        problemResponse(problem("invite_invalid", 422, "req-inv"), 422),
      ),
    );
    const first = renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite#axi_bad"],
    });
    let alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("This invite is not valid or has been revoked.");
    expect(alert).toHaveTextContent("invite_invalid");
    expect(alert).toHaveTextContent("req-inv");
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Cancel" })).toHaveAttribute("href", "/");
    first.unmount();

    const paste = renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite"],
    });
    expect(await screen.findByRole("link", { name: "Cancel" })).toHaveAttribute("href", "/");
    paste.unmount();

    server.resetHandlers();
    server.use(
      meHandler(activeWith([])),
      previewHandler(),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, () =>
        problemResponse(problem("conflict", 409, "req-conflict"), 409),
      ),
    );
    const second = renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite#axi_used"],
    });
    expect(await screen.findByText("Used team")).toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole("button", { name: "Join team" }));
    alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(
      "That change conflicts with the current state. Reload and try again.",
    );
    expect(alert).toHaveTextContent("conflict");
    expect(alert).toHaveTextContent("req-conflict");
    expect(second.router.state.location.pathname).toBe("/invite");
  });

  it("redeem_dialog_ignores_escape_while_joining", async () => {
    const beta = team("t-beta", "Beta");
    let currentMe = activeWith([]);
    let redeemStarted = false;
    let releaseRedeem: () => void = () => undefined;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => HttpResponse.json(currentMe)),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => HttpResponse.json(currentMe.teams)),
      previewHandler(),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, async () => {
        redeemStarted = true;
        await new Promise<void>((resolve) => {
          releaseRedeem = resolve;
        });
        currentMe = activeWith([membership(beta)]);
        return HttpResponse.json(membership(beta));
      }),
      http.get(`${API_ORIGIN}/api/v1/teams/t-beta`, () =>
        HttpResponse.json(sampleTeamDetail({ team: beta, role: "member", members: [] })),
      ),
    );
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/teams"] });
    await screen.findByRole("heading", { name: "Teams" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Join with invite" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("Invite link or code"), "axi_pasted");
    await user.click(within(dialog).getByRole("button", { name: "Check invite" }));
    expect(await within(dialog).findByText("Beta")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Join team" }));
    await waitFor(() => expect(redeemStarted).toBe(true));
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    releaseRedeem();
    await waitFor(() => expect(router.state.location.pathname).toBe("/teams/t-beta"));
    expect(await screen.findByRole("heading", { name: "Beta" })).toBeInTheDocument();
  });

  it("invite_page_offers_no_way_out_while_joining", async () => {
    const alpha = team("t-alpha", "Alpha");
    server.use(
      meHandler(activeWith([])),
      previewHandler(),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, async () => {
        await delay("infinite");
        return HttpResponse.json(membership(alpha));
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/invite#axi_one"] });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Join team" }));
    expect(await screen.findByRole("button", { name: "Joining…" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Open in the app" })).toBeDisabled();
  });

  it("leaving_the_invite_page_while_joining_does_not_pull_the_user_back", async () => {
    const alpha = team("t-alpha", "Alpha");
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    let meCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(activeWith(meCalls > 1 ? [membership(alpha)] : []));
      }),
      previewHandler(),
      http.post(`${API_ORIGIN}/api/v1/invites/redeem`, async () => {
        await held;
        return HttpResponse.json(membership(alpha));
      }),
    );
    const { router } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/invite#axi_one"],
    });
    await userEvent.setup().click(await screen.findByRole("button", { name: "Join team" }));
    await act(async () => {
      await router.navigate("/");
    });
    release();
    await waitFor(() => expect(meCalls).toBe(2));
    expect(router.state.location.pathname).toBe("/");
  });
});
