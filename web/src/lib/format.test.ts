import { describe, expect, it } from "vitest";
import { formatDate, formatDateTime, isSafeHttpUrl, isUuid } from "@/lib/format";

describe("format helpers", () => {
  it("is_safe_http_url_accepts_http_and_https_and_rejects_other_schemes", () => {
    expect(isSafeHttpUrl("https://axongw.local:44400/ui/console")).toBe(true);
    expect(isSafeHttpUrl("http://127.0.0.1:8080")).toBe(true);
    expect(isSafeHttpUrl("javascript:alert(1)")).toBe(false);
    expect(isSafeHttpUrl("data:text/html,x")).toBe(false);
    expect(isSafeHttpUrl("ftp://host")).toBe(false);
    expect(isSafeHttpUrl("")).toBe(false);
    expect(isSafeHttpUrl(null)).toBe(false);
  });

  it("is_uuid_accepts_canonical_uuids_and_rejects_non_uuids", () => {
    expect(isUuid("01950000-0000-7000-8000-000000000001")).toBe(true);
    expect(isUuid("not-a-uuid")).toBe(false);
    expect(isUuid("")).toBe(false);
  });

  it("format_date_time_returns_readable_text_and_handles_missing_values", () => {
    expect(formatDateTime("2026-12-26T12:34:56Z").length).toBeGreaterThan(0);
    expect(formatDateTime(null)).toBe("—");
    expect(formatDateTime(undefined)).toBe("—");
    expect(formatDate("2026-12-26T12:34:56Z").length).toBeGreaterThan(0);
    expect(formatDate(null)).toBe("—");
    expect(formatDate(undefined)).toBe("—");
  });
});
