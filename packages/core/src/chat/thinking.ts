/** The agent's levels as the owner reads them; any other level shows as the agent names it. */
const LEVEL_WORDS: Readonly<Record<string, string>> = {
  auto: "auto",
  high: "high",
  low: "low",
  medium: "medium",
  minimal: "minimal",
  off: "off",
  xhigh: "extra high",
};

export function levelWord(level: string): string {
  return LEVEL_WORDS[level] ?? level;
}
