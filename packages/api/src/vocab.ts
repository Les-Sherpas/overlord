/**
 * The workspace's words for the vocabulary's terms (`crates/overlord/src/vocab.rs`), as the snapshot's `vocab` part
 * carries them.
 */
import type { PanelRead } from "./client/types.gen";

export type Vocab = PanelRead["vocab"];

/** No workspace, no stored words: the vocabulary's own terms. */
export const NO_VOCAB: Vocab = {};
