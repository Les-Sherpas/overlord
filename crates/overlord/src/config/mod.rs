//! `src/config/*`: the settings library. `config get`'s rows (`settings`), their shape (`row`), the stored settings
//! later layers read theirs from (`stored`), the host-wide `overlordd.json` (`daemon`), the Secrets and Vocabulary
//! sections, the panel's flags, `MAIN_ONLY` and the own-verb child.

pub mod daemon;
pub mod own_verb;
pub mod panel;
pub mod prompt_rows;
pub mod row;
pub mod secret_rows;
pub mod settings;
pub mod stored;
pub mod vocab_rows;

pub use daemon::{DaemonFile, api_host, daemon_setting};
pub use own_verb::OwnVerb;
pub use panel::{internal_notices, scouts_paused, section_flags};
pub use row::{Section, Setting};
pub use settings::{
    Planned, Slot, SlotSource, SlotWrite, Writer, control_kind, overlord_writes, plan_set,
    plan_unset, register_slot, reread, set_setting, setting, settings, unset_setting,
    written_detail,
};
