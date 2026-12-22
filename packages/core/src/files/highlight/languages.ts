/** The languages the file panel colours, by Shiki's ids. */
export const LANGS = [
  "c",
  "cpp",
  "csharp",
  "css",
  "fish",
  "go",
  "html",
  "java",
  "javascript",
  "json",
  "jsx",
  "kotlin",
  "lua",
  "php",
  "python",
  "ruby",
  "rust",
  "scss",
  "shellscript",
  "sql",
  "svelte",
  "swift",
  "toml",
  "tsx",
  "typescript",
  "vue",
  "xml",
  "yaml",
] as const;

export type Lang = (typeof LANGS)[number];

/** Each extension overlordd serves as code (`kind_by_ext` in `crates/overlord/src/api/files.rs`), and `.json`. */
const BY_EXT: Readonly<Record<string, Lang>> = {
  bash: "shellscript",
  c: "c",
  cjs: "javascript",
  cpp: "cpp",
  cs: "csharp",
  css: "css",
  fish: "fish",
  go: "go",
  h: "c",
  hpp: "cpp",
  html: "html",
  java: "java",
  js: "javascript",
  json: "json",
  jsx: "jsx",
  kt: "kotlin",
  lua: "lua",
  mjs: "javascript",
  php: "php",
  py: "python",
  rb: "ruby",
  rs: "rust",
  scss: "scss",
  sh: "shellscript",
  sql: "sql",
  svelte: "svelte",
  swift: "swift",
  toml: "toml",
  ts: "typescript",
  tsx: "tsx",
  vue: "vue",
  xml: "xml",
  yaml: "yaml",
  yml: "yaml",
  zsh: "shellscript",
};

/** The language a file path's extension names; null for any other file, which stays plain. */
export function langOfPath(path: string): Lang | null {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) {
    return null;
  }
  const ext = name.slice(dot + 1).toLowerCase();
  return Object.hasOwn(BY_EXT, ext) ? (BY_EXT[ext] ?? null) : null;
}

/** The language a Markdown fence's info string names: an extension `langOfPath` knows, a `LANGS` id, or `shell`. */
export function langOfFence(info: string): Lang | null {
  const word = info.trim().toLowerCase();
  if (word === "shell") {
    return "shellscript";
  }
  if (Object.hasOwn(BY_EXT, word)) {
    return BY_EXT[word] ?? null;
  }
  return LANGS.find((lang) => lang === word) ?? null;
}
