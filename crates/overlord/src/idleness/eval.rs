//! The declaration eval behind `just declare-eval` (docs/reports/declare-eval/README.md): replay a worker's stop against
//! the builder brief and the declaration tools, and score the one tool the model calls.
//!
//! A [`Fixture`] is one stop as the agent sees it: the tail of its transcript, the facts Overlord holds for its task,
//! and the call it should make ([`Expect`]). The model is asked through Mimic, in this process, with the brief as the
//! system prompt and `subject_depend`, `subject_block`, `subject_close`, `ask` and `continue_working` as tools. An answer
//! scores when its tool and case match exactly, every required field is present, and its arguments are valid the way the
//! verbs will judge them (`cases::check_target`, `cases::check_probe`, a probe script that parses).
//!
//! The report is a confusion matrix by group (the fixture's group against the group the answer belongs to), so a
//! confused pair shows as one cell. `--offline` scores the answers recorded in the fixture set's `baseline` block instead
//! of calling a model, which is what CI runs.
