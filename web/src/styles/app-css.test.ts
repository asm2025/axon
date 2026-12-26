import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

describe("app.css", () => {
  it("app_css_imports_tailwind_before_tokens", () => {
    const css = readFileSync(resolve(process.cwd(), "src/styles/app.css"), "utf8");
    const tailwindIndex = css.indexOf('@import "tailwindcss"');
    const tokensIndex = css.indexOf('@import "./tokens.css" layer(components)');
    expect(tailwindIndex).toBeGreaterThanOrEqual(0);
    expect(tokensIndex).toBeGreaterThanOrEqual(0);
    expect(tailwindIndex).toBeLessThan(tokensIndex);
  });
});
