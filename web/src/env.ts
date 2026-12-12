import { z } from "zod";

export const EnvSchema = z.object({
  /** Whatever `--mode` names: a custom mode (`analyze`, `staging`) must not fail the boot. */
  MODE: z.string(),
  /** Absent in the app overlordd serves and behind the dev proxy: both reach `/api` on their own origin. */
  VITE_OVERLORD_API: z.url().optional(),
  /** The project every page reads by default, as overlord names it. */
  VITE_OVERLORD_PROJECT: z.string().default("/perso/overlord"),
});

type Env = z.infer<typeof EnvSchema>;

export const env: Env = EnvSchema.parse(import.meta.env);
