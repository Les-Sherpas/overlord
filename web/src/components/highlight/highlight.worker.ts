import type { HighlightCancel, HighlightRequest } from "@overlord/core/files/highlight/protocol";
import { serve } from "./tokenize";

const handle = serve((reply) => self.postMessage(reply));
self.onmessage = (event: MessageEvent<HighlightRequest | HighlightCancel>) => {
  void handle(event.data);
};
