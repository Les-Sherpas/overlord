import { useNavigate } from "@tanstack/react-router";

/**
 * Takes the user to `session`'s chat, keeping the search (the workspace, and `artifact=<id>`: the dock keeps the Artifacts
 * tab open across the page change, and the pick waiting in the panel with it).
 */
export function useOpenChat(session: string | undefined): () => void {
  const navigate = useNavigate();
  return () => {
    if (session !== undefined) {
      void navigate({ params: { name: session }, search: true, to: "/sessions/$name" });
    }
  };
}
