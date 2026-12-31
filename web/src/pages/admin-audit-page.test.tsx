import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { components } from "@/api/schema";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  activeAdminMe,
  meHandler,
  pendingCountHandler,
  sampleAuditEvent,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

type AuditEvent = components["schemas"]["AuditEvent"];
type AuditPage = components["schemas"]["AuditPage"];

const AUDIT_KINDS = [
  "user_provisioned",
  "bootstrap_admin_granted",
  "user_approved",
  "user_disabled",
  "user_enabled",
  "role_changed",
  "user_deleted",
  "gateway_token_created",
  "gateway_token_revoked",
  "team_created",
  "team_renamed",
  "team_deleted",
  "team_invite_created",
  "team_invite_revoked",
  "team_member_joined",
  "team_member_removed",
  "team_member_left",
  "team_role_changed",
  "provider_key_created",
  "provider_key_rotated",
  "provider_key_deleted",
  "provider_enabled",
  "provider_disabled",
];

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

function auditPage(events: AuditEvent[], total: number = events.length, page = 1): AuditPage {
  return { items: events, page, page_size: 50, total };
}

function auditHandlerRecording(
  events: AuditEvent[],
  requests: URL[],
  total: number = events.length,
) {
  return http.get(`${API_ORIGIN}/api/v1/admin/audit`, ({ request }) => {
    const url = new URL(request.url);
    requests.push(url);
    return HttpResponse.json(auditPage(events, total, Number(url.searchParams.get("page") ?? "1")));
  });
}

describe("Admin Audit page", () => {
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

  it("audit_timeline_renders_events_with_glyphs_mono_kinds_and_structured_details", async () => {
    const actor = "01950000-0000-7000-8000-000000000011";
    const subject = "01950000-0000-7000-8000-000000000012";
    const events = [
      sampleAuditEvent({
        id: "e1",
        kind: "user_approved",
        actor_id: actor,
        subject_user_id: subject,
        occurred_at: "2026-12-26T12:00:00Z",
        details: {},
      }),
      sampleAuditEvent({
        id: "e2",
        kind: "role_changed",
        actor_id: actor,
        subject_user_id: subject,
        occurred_at: "2026-12-26T11:00:00Z",
        details: { from: "member", to: "admin" },
      }),
      sampleAuditEvent({
        id: "e3",
        kind: "user_disabled",
        actor_id: actor,
        subject_user_id: subject,
        occurred_at: "2026-12-26T10:00:00Z",
        details: {},
      }),
      sampleAuditEvent({
        id: "e4",
        kind: "user_provisioned",
        actor_id: actor,
        subject_user_id: subject,
        occurred_at: "2026-12-26T09:00:00Z",
        details: { status: "pending" },
      }),
    ];
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      http.get(`${API_ORIGIN}/api/v1/admin/audit`, () => HttpResponse.json(auditPage(events))),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit"] });
    await screen.findByRole("heading", { name: "Audit" });
    const timeline = await screen.findByRole("list", { name: "Audit events" });
    const items = within(timeline).getAllByRole("listitem");
    expect(items).toHaveLength(4);
    expect(timeline.querySelectorAll("time")).toHaveLength(4);

    const expectations: [string, string][] = [
      ["user_approved", "●"],
      ["role_changed", "▲"],
      ["user_disabled", "✕"],
      ["user_provisioned", "○"],
    ];
    for (const [kind, glyph] of expectations) {
      const kindElement = within(timeline).getByText(kind);
      expect(kindElement).toHaveClass("label-mono");
      const row = kindElement.closest("li");
      expect(row).not.toBeNull();
      if (row === null) {
        throw new Error(`No row for ${kind}.`);
      }
      expect(within(row).getByText(glyph)).toBeInTheDocument();
    }
    expect(within(timeline).getAllByText(actor).length).toBe(4);
    expect(within(timeline).getAllByText(subject).length).toBe(4);
    expect(within(timeline).getByText("member → admin")).toBeInTheDocument();
    expect(within(timeline).getByText("status: pending")).toBeInTheDocument();
  });

  it("provider_key_created_renders_the_provider_detail", async () => {
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      http.get(`${API_ORIGIN}/api/v1/admin/audit`, () =>
        HttpResponse.json(
          auditPage([
            sampleAuditEvent({
              id: "e1",
              kind: "provider_key_created",
              details: { provider: "groq" },
            }),
          ]),
        ),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit"] });
    await screen.findByRole("heading", { name: "Audit" });
    const timeline = await screen.findByRole("list", { name: "Audit events" });
    expect(within(timeline).getByText("provider_key_created")).toBeInTheDocument();
    expect(within(timeline).getByText("provider: groq")).toBeInTheDocument();
  });

  it("audit_filters_by_kind_range_preset_custom_dates_and_user_uuid", async () => {
    const requests: URL[] = [];
    const userId = "01950000-0000-7000-8000-0000000000ab";
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([sampleAuditEvent({ id: "e1" })], requests),
    );
    renderApp({
      userManager: makeManager(),
      initialEntries: [`/admin/audit?user=${userId}`],
    });
    await screen.findByRole("heading", { name: "Audit" });
    await waitFor(() => {
      expect(requests.at(-1)?.searchParams.get("user")).toBe(userId);
    });

    const user = userEvent.setup();
    await user.selectOptions(screen.getByLabelText("Kind"), "team_created");
    await waitFor(() => expect(requests.at(-1)?.searchParams.get("kind")).toBe("team_created"));

    await user.click(screen.getByRole("button", { name: "24h" }));
    let presetFrom = "";
    await waitFor(() => {
      const value = requests.at(-1)?.searchParams.get("from") ?? "";
      expect(value).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/);
      presetFrom = value;
    });
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(requests.filter((url) => url.searchParams.get("from") === presetFrom)).toHaveLength(1);

    await user.click(screen.getByRole("button", { name: "Custom" }));
    const fromInput = await screen.findByLabelText("From");
    const toInput = screen.getByLabelText("To");
    fireEvent.change(fromInput, { target: { value: "2026-01-01T00:00" } });
    fireEvent.change(toInput, { target: { value: "2026-01-02T00:00" } });
    const expectedFrom = new Date("2026-01-01T00:00").toISOString();
    const expectedTo = new Date("2026-01-02T00:00").toISOString();
    await waitFor(() => {
      const last = requests.at(-1);
      expect(last?.searchParams.get("from")).toBe(expectedFrom);
      expect(last?.searchParams.get("to")).toBe(expectedTo);
      expect(last?.searchParams.get("kind")).toBe("team_created");
      expect(last?.searchParams.get("user")).toBe(userId);
    });
    expect(
      within(screen.getByLabelText("Kind"))
        .getAllByRole("option")
        .map((option) => option.getAttribute("value")),
    ).toEqual(expect.arrayContaining(AUDIT_KINDS));
  });

  it("invalid_user_id_filter_shows_validation_error_without_fetching", async () => {
    const requests: URL[] = [];
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([sampleAuditEvent({ id: "e1" })], requests),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit"] });
    await screen.findByRole("heading", { name: "Audit" });
    await waitFor(() => expect(requests.length).toBeGreaterThanOrEqual(1));
    const before = requests.length;
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("User ID"), "not-a-uuid");
    await user.click(screen.getByRole("button", { name: "Apply filters" }));
    expect(await screen.findByText("Enter a valid UUID.")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(requests.length).toBe(before);
    for (const url of requests) {
      expect(url.searchParams.has("user")).toBe(false);
    }
  });

  it("changing_audit_filter_resets_pagination_to_page_one", async () => {
    const requests: URL[] = [];
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([sampleAuditEvent({ id: "e1" })], requests, 120),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit"] });
    await screen.findByRole("heading", { name: "Audit" });
    await waitFor(() => expect(requests.at(-1)?.searchParams.get("page")).toBe("1"));
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Next" }));
    await waitFor(() => expect(requests.at(-1)?.searchParams.get("page")).toBe("2"));
    await user.selectOptions(screen.getByLabelText("Kind"), "team_created");
    await waitFor(() => {
      const last = requests.at(-1);
      expect(last?.searchParams.get("kind")).toBe("team_created");
      expect(last?.searchParams.get("page")).toBe("1");
    });
  });

  it("refresh_recomputes_the_preset_range", async () => {
    const requests: URL[] = [];
    let now = Date.parse("2026-12-26T12:00:00Z");
    vi.spyOn(Date, "now").mockImplementation(() => now);
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([sampleAuditEvent({ id: "e1" })], requests),
    );
    renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/audit"],
    });
    await screen.findByRole("heading", { name: "Audit" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "24h" }));
    const firstFrom = new Date(now - 24 * 60 * 60 * 1000).toISOString();
    await waitFor(() => expect(requests.at(-1)?.searchParams.get("from")).toBe(firstFrom));
    now += 60 * 60 * 1000;
    const secondFrom = new Date(now - 24 * 60 * 60 * 1000).toISOString();
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() =>
      expect(requests.some((url) => url.searchParams.get("from") === secondFrom)).toBe(true),
    );
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(requests.filter((url) => url.searchParams.get("from") === firstFrom)).toHaveLength(1);
    expect(secondFrom).not.toBe(firstFrom);
  });

  it("returning_to_the_custom_range_applies_the_dates_it_shows", async () => {
    const requests: URL[] = [];
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([], requests),
    );
    const { queryClient } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/audit"],
    });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Custom" }));
    fireEvent.change(screen.getByLabelText("From"), { target: { value: "2026-12-01T10:00" } });
    await user.click(screen.getByRole("button", { name: "24h" }));
    await user.click(screen.getByRole("button", { name: "Custom" }));
    expect(screen.getByLabelText("From")).toHaveValue("2026-12-01T10:00");
    const [active] = queryClient
      .getQueryCache()
      .findAll({ queryKey: ["admin", "audit"], type: "active" });
    expect(active?.queryKey[2]).toMatchObject({
      from: new Date("2026-12-01T10:00").toISOString(),
      to: "",
    });
  });

  it("an_invalid_user_in_the_url_shows_the_field_error", async () => {
    const requests: URL[] = [];
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([], requests),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit?user=nope"] });
    expect(await screen.findByText("Enter a valid UUID.")).toBeInTheDocument();
    await waitFor(() => expect(requests.length).toBeGreaterThan(0));
    expect(requests.every((url) => !url.searchParams.has("user"))).toBe(true);
  });

  it("audit_rows_label_each_id", async () => {
    const event = sampleAuditEvent({
      actor_id: "id-actor",
      subject_user_id: "id-user",
      subject_team_id: "id-team",
      subject_id: "id-item",
    });
    server.use(
      meHandler(activeAdminMe()),
      pendingCountHandler(0),
      auditHandlerRecording([event], []),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit"] });
    const row = await screen.findByRole("listitem", { name: "" });
    for (const [label, id] of [
      ["Actor", "id-actor"],
      ["User", "id-user"],
      ["Team", "id-team"],
      ["Item", "id-item"],
    ] as const) {
      expect(within(row).getByText(label).nextElementSibling).toHaveTextContent(id);
    }
  });
});
