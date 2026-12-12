/**
 * A string store that may refuse: `read` gives null when the key is absent or the store refuses, `write` false. `write`
 * with null drops the key.
 */
export type StringStore = {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string | null) => boolean;
};
