import { describe, expect, it } from "vitest";

import enLocale from "../../locales/en.json";
import ptBrLocale from "../../locales/pt-BR.json";

/**
 * External third-party skill import labels explicitly name Hermes as an
 * external source alongside Antigravity, not as AuraDesk product branding.
 */
const EXTERNAL_IMPORTER_ALLOWLIST = new Set([
  "agentsHub.skills.subtitle",
  "agentsHub.skills.importLocalAction",
  "agentsHub.skills.sources.hermes_import",
]);

function collectLocaleStrings(
  node: unknown,
  prefix = "",
  out: Array<{ key: string; value: string }> = []
): Array<{ key: string; value: string }> {
  if (typeof node === "string") {
    out.push({ key: prefix, value: node });
    return out;
  }
  if (node && typeof node === "object" && !Array.isArray(node)) {
    for (const [k, v] of Object.entries(node)) {
      collectLocaleStrings(v, prefix ? `${prefix}.${k}` : k, out);
    }
  }
  return out;
}

describe("Aura product identity in UI locales", () => {
  it.each([
    ["pt-BR", ptBrLocale],
    ["en", enLocale],
  ])("contains no user-visible Hermes product branding in %s", (_lang, locale) => {
    const entries = collectLocaleStrings(locale);
    const violations = entries.filter(
      ({ key, value }) =>
        !EXTERNAL_IMPORTER_ALLOWLIST.has(key) && /\bhermes\b/i.test(value)
    );
    expect(violations).toEqual([]);
  });

  it("uses Aura branding for proposals and CLI status labels", () => {
    expect(ptBrLocale.dashboard.proposalsTitle).toBe("Propostas da Aura");
    expect(enLocale.dashboard.proposalsTitle).toBe("Aura Proposals");

    expect(ptBrLocale.settings.items.aiProvider.hermesCli).toBe("Aura CLI");
    expect(enLocale.settings.items.aiProvider.hermesCli).toBe("Aura CLI");

    expect(ptBrLocale.hermes.cliOnline).toContain("Aura CLI");
    expect(ptBrLocale.hermes.cliOffline).toContain("Aura CLI");
    expect(ptBrLocale.hermes.useCliLabel).toContain("Aura CLI");

    expect(enLocale.hermes.cliOnline).toContain("Aura CLI");
    expect(enLocale.hermes.cliOffline).toContain("Aura CLI");
    expect(enLocale.hermes.useCliLabel).toContain("Aura CLI");
  });
});
