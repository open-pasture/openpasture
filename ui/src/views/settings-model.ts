// The words and order of Settings. Pure, tested in settings.test.ts.

import type { Brain, BrainId, BrainTest, SecretName } from "../api";
import { SETTINGS_GROUPS, type SettingsGroup } from "../registry";

// What a label is called in a link: "#/settings/fit-checks" opens on Fit checks.
export const slug = (label: string) => label.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

// Rows into their groups, in the groups' order, then each group's own; built-ins first on a tie.
export function grouped<T extends { group: SettingsGroup; order: number }>(rows: readonly T[]): { group: SettingsGroup; rows: T[] }[] {
  return SETTINGS_GROUPS.map((group) => ({
    group,
    rows: rows.filter((r) => r.group === group).sort((a, b) => a.order - b.order),
  })).filter((g) => g.rows.length > 0);
}

// What each decision engine is and what it needs, in a line. The heuristic is op-brain's
// heuristic.rs: field notes by their words, then the planned graze end, then rest.
export const ENGINE_ABOUT: Record<BrainId, string> = {
  heuristic: "Built-in rules, no AI. Looks for words like short, muddy or plenty in your field notes; with no notes, it goes by the date the paddock was planned to be grazed until. Moves go to the paddock rested longest. Works without internet or an account. Can't answer questions you text.",
  codex: "OpenAI's Codex program on this computer, signed in to your own account there. Needs internet. Can't answer questions you text.",
  claude: "Anthropic's Claude Code program on this computer, signed in to your own account there. Needs internet.",
  anthropic: "Claude over the internet, paid for with your own Anthropic API key.",
  openai: "OpenAI's models over the internet, paid for with your own OpenAI API key.",
  compatible: "Any other model server that speaks OpenAI's API, such as one on your own network.",
  hosted: "The engine of another openpasture server, with a key from whoever runs it.",
};

export const ready = (b: Pick<Brain, "available" | "signed_in">) => b.available && b.signed_in;

// Whether an engine can be used, and whether it is the one deciding, in words.
export function engineState(b: Pick<Brain, "available" | "signed_in" | "detail">, on: boolean): { text: string; tone: "ok" | "warn" | "dim" } {
  if (ready(b)) return on ? { text: "In use", tone: "ok" } : { text: "Ready", tone: "ok" };
  const what = b.detail ? `Not set up: ${b.detail}` : "Not set up";
  return on ? { text: `In use. ${what}`, tone: "warn" } : { text: what, tone: "dim" };
}

const SAYS: Record<string, string> = {
  STAY: "stay", MOVE: "move", NEEDS_INFO: "it needs to know more first", HOLD: "hold today's strip",
};

// A trial decision's answer: "Works. For your farm today it says: stay (sonnet, 3.2 s)."
export function testWords(t: BrainTest): string {
  if (!t.ok) return t.detail;
  const m = /^([A-Z_]+)(?: \((.+)\))?$/.exec(t.detail);
  const says = m && SAYS[m[1]];
  if (!says) return `Works. ${t.detail}`;
  const how = [m[2], t.ms >= 100 ? `${(t.ms / 1000).toFixed(1)} s` : undefined].filter(Boolean).join(", ");
  return `Works. For your farm today it says: ${says}${how ? ` (${how})` : ""}.`;
}

export const SECRET_LABEL: Partial<Record<SecretName, string>> = {
  anthropic_api_key: "Anthropic API key",
  openai_api_key: "OpenAI API key",
  compatible_base_url: "Server address (base URL)",
  compatible_api_key: "API key, if it asks for one",
  hosted_api_key: "openpasture key",
  hosted_url: "Server address, if not api.openpasture.dev",
  firecrawl_api_key: "Firecrawl key",
};
// Addresses, shown as typed; the rest are keys and stay hidden.
export const isAddress = (n: SecretName) => n === "compatible_base_url" || n === "hosted_url";
