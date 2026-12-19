//! The `overlord` binary's library: the verb registry (`cli`), workspace resolution (`resolve`), the records of who
//! exists (`store`, `pins`, `bind`), the settings library (`config`, with `telemetry`'s settings), the secrets store
//! (`secrets`), the workspace's words (`vocab`), the swarm context and its reads (`swarm`), the identity and main
//! gates (`caller`), what overlordd and the verbs tell a session (`notice`), the daemon runtime (`daemon`) and its
//! HTTP surface (`api`), the session host (`rpc`, `session_host`) and the session files (`session_files`). Modules
//! mirror `src/`.

pub mod agentation;
pub mod api;
pub mod approvals;
pub mod atomic_file;
pub mod audit;
pub mod backup;
pub mod bind;
pub mod browser;
pub mod build;
pub mod caller;
pub mod capability;
pub mod catalog;
pub mod chantiers;
pub mod ci_main;
pub mod cli;
pub mod client;
pub mod clip;
pub mod conditions;
pub mod config;
pub mod cron;
pub mod daemon;
pub mod date_parse;
pub mod digest;
pub mod doctor;
pub mod egress;
pub mod footprint;
pub mod future;
pub mod github_app;
pub mod github_broker;
pub mod github_quota;
pub mod guard;
pub mod hindsight;
pub mod idleness;
pub mod jobs;
pub mod lavish;
pub mod lenses;
pub mod locks;
pub mod mcp;
pub mod mcp_auth;
pub mod mcp_servers;
pub mod memory;
pub mod merge;
pub mod mesh;
pub mod mesh_bridge;
pub mod mimic;
pub mod model;
pub mod models_file;
pub mod node;
pub mod notice;
pub mod omp;
pub mod orchestrator;
pub mod pins;
pub mod pins_pass;
pub mod plugins;
pub mod processes;
pub mod profile;
pub mod prompts;
pub mod resolve;
pub mod retention;
pub mod role_models;
pub mod roles;
pub mod rpc;
pub mod secret_file;
pub mod secrets;
pub mod session_access;
pub mod session_files;
pub mod session_host;
pub mod sha;
pub mod shell;
pub mod skill_source_entries;
pub mod skill_sources;
pub mod spinoff;
pub mod store;
pub mod supervisor;
pub mod swarm;
pub mod telemetry;
pub mod terminal;
pub mod titles;
pub mod tool_pins;
pub mod trim;
pub mod upgrade;
pub mod usage;
pub mod vault;
pub mod vigie;
pub mod vocab;
pub mod watch429;
pub mod watcher;
pub mod web_sessions;

#[cfg(test)]
mod tests;
