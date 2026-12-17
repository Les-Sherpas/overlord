import { BrainIcon } from "lucide-react";
import { memo } from "react";
import { EVENT_PROSE, EventLine } from "./EventLine";
import { transcriptText } from "./transcript.i18n";

/** The session's thinking, closed by default: its first line says what it is about. */
export const Thinking = memo(function Thinking({
  openKey,
  text,
}: {
  readonly openKey?: string | undefined;
  readonly text: string;
}) {
  return (
    <EventLine
      body={<p className={EVENT_PROSE}>{text}</p>}
      detail={text.split("\n", 1)[0] ?? ""}
      detailInBody
      icon={<BrainIcon />}
      lead={transcriptText("thinking")}
      openKey={openKey}
    />
  );
});
