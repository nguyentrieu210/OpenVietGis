import {normalizeCommand} from "../command-search";

export function matchesPlugin(query: string, fields: readonly (string | undefined)[]) {
  const text = normalizeCommand(fields.filter(Boolean).join(" "));
  return normalizeCommand(query).split(/\s+/).filter(Boolean).every(term => text.includes(term));
}
