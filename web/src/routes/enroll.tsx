import { createFileRoute } from "@tanstack/react-router";
import { z } from "zod";
import { EnrollPage } from "@/features/auth/EnrollPage";

export const Route = createFileRoute("/enroll")({
  validateSearch: z.object({ redirect: z.string().optional().catch(undefined) }),
  component: EnrollPage,
});
