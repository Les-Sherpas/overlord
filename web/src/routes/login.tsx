import { createFileRoute } from "@tanstack/react-router";
import { z } from "zod";
import { LoginPage } from "@/features/auth/LoginPage";

export const Route = createFileRoute("/login")({
  // `fresh`: the page that sent the owner here wants a new sign-in even though this browser has a session (a step
  // overlordd guards asks for one under five minutes old). `error`: the slug overlordd's Google callback refused with.
  validateSearch: z.object({
    error: z.string().optional().catch(undefined),
    fresh: z.boolean().optional().catch(undefined),
    redirect: z.string().optional().catch(undefined),
  }),
  component: LoginPage,
});
