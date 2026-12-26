import { readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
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

  it("app_css_keeps_the_numeric_tailwind_spacing_scale", () => {
    // The design's steps 5 to 8 are 24 to 64 px, so mapping them would turn h-7 into 48 px.
    const css = readFileSync(resolve(process.cwd(), "src/styles/app.css"), "utf8");
    expect(css).not.toMatch(/--spacing-\d/);
  });

  it("app_css_makes_touch_targets_44px_wide_and_high", () => {
    const css = readFileSync(resolve(process.cwd(), "src/styles/app.css"), "utf8");
    const coarse = css.slice(css.indexOf("@media (pointer: coarse)"));
    const rule = /\.ax-touch[^{]*\{([^}]*)\}/.exec(coarse)?.[1] ?? "";
    expect(rule).toContain("min-width: 44px");
    expect(rule).toContain("min-height: 44px");
  });

  it("components_use_type_recipes_for_body_and_caption", () => {
    const root = resolve(process.cwd(), "src");
    const files = readdirSync(root, { recursive: true, encoding: "utf8" }).filter(
      (name) => name.endsWith(".tsx") && !name.endsWith(".test.tsx"),
    );
    expect(files.length).toBeGreaterThan(0);
    for (const file of files) {
      expect(readFileSync(join(root, file), "utf8"), file).not.toMatch(/text-\[1[24]px\]/);
    }
  });
});
