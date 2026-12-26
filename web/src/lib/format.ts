const DATE_TIME_FORMAT = new Intl.DateTimeFormat("en-US", {
  dateStyle: "medium",
  timeStyle: "short",
});
const DATE_FORMAT = new Intl.DateTimeFormat("en-US", { dateStyle: "medium" });
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function formatWith(formatter: Intl.DateTimeFormat, iso: string | null | undefined): string {
  if (iso === null || iso === undefined || iso.length === 0) {
    return "—";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return "—";
  }
  return formatter.format(date);
}

export function formatDateTime(iso: string | null | undefined): string {
  return formatWith(DATE_TIME_FORMAT, iso);
}

export function formatDate(iso: string | null | undefined): string {
  return formatWith(DATE_FORMAT, iso);
}

export function isSafeHttpUrl(raw: string | null | undefined): boolean {
  if (raw === null || raw === undefined || raw.length === 0) {
    return false;
  }
  try {
    const parsed = new URL(raw);
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}

export function isUuid(value: string): boolean {
  return UUID_PATTERN.test(value);
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
