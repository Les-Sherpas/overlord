import { createFileRoute } from "@tanstack/react-router";
import { z } from "zod";
import { LoginPage } from "@/features/auth/LoginPage";

export const Route = createFileRoute("/login")({
  // `fresh`: the page that sent the owner here wants a new sign-in even though this browser has a session (overlordd
  // asks for one under five minutes old before adding a passkey).
  validateSearch: z.object({
    fresh: z.boolean().optional().catch(undefined),
    redirect: z.string().optional().catch(undefined),
  }),
  component: LoginPage,
});
