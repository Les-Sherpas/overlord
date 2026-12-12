import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  deleteApiSecretsByScopeByNameMutation,
  putApiSecretsByScopeByNameMutation,
} from "../client/@tanstack/react-query.gen";
import { invalidateSettings } from "./query";

/** A sealed secret's writes: set (or rotate) its value, delete it. The settings are read again once one lands: the row's mask, age and readers move. */
export function useSecretWrites(project: string) {
  const queryClient = useQueryClient();
  const settled = { onSuccess: () => invalidateSettings(queryClient, project) };
  return {
    put: useMutation({ ...putApiSecretsByScopeByNameMutation(), ...settled }),
    remove: useMutation({ ...deleteApiSecretsByScopeByNameMutation(), ...settled }),
  };
}
