import { describe, expect, it } from "vitest";
import {
  buildAppInviteDeepLink,
  buildInviteLink,
  extractInviteCode,
  isInvitePath,
} from "@/lib/invite";

describe("invite helpers", () => {
  it("build_invite_link_uses_web_url_without_trailing_slash_and_fragment", () => {
    expect(buildInviteLink("https://axongw.local:44415/", "axi_abc")).toBe(
      "https://axongw.local:44415/invite#axi_abc",
    );
    expect(buildInviteLink(null, "axi_abc")).toBe(`${window.location.origin}/invite#axi_abc`);
  });

  it("build_app_invite_deep_link_uses_flavor_scheme_for_each_env", () => {
    expect(buildAppInviteDeepLink("development", "axi_abc")).toBe(
      "io.github.asm2025.axon.dev:/invite/axi_abc",
    );
    expect(buildAppInviteDeepLink("qa", "axi_abc")).toBe(
      "io.github.asm2025.axon.qa:/invite/axi_abc",
    );
    expect(buildAppInviteDeepLink("production", "axi_abc")).toBe(
      "io.github.asm2025.axon:/invite/axi_abc",
    );
  });

  it("extract_invite_code_parses_raw_codes_web_links_and_app_deep_links", () => {
    expect(extractInviteCode("  axi_123  ")).toBe("axi_123");
    expect(extractInviteCode("https://axongw.local:44415/invite#axi_123")).toBe("axi_123");
    expect(extractInviteCode("io.github.asm2025.axon.dev:/invite/axi_123")).toBe("axi_123");
    expect(extractInviteCode("")).toBe("");
    expect(extractInviteCode("#")).toBe("");
  });

  it("is_invite_path_matches_invite_route_with_or_without_fragment", () => {
    expect(isInvitePath("/invite")).toBe(true);
    expect(isInvitePath("/invite#axi_123")).toBe(true);
    expect(isInvitePath("/teams")).toBe(false);
    expect(isInvitePath("/invited")).toBe(false);
  });
});
