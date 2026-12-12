//! The merge orchestrator: the one standing session per workspace that calls merge slots (`merge::slots`). Its
//! keeper (`keep`) holds it running.

pub mod keep;
