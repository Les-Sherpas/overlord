//! `src/telemetry/*`: the `otel.*` settings and the headers secret (`config`), the SDK and the helpers overlord's
//! code calls (`otel`), the process's `tracing` subscriber (`subscriber`), the attribute allowlist, the
//! gauges, the boot loop's records pass (`pass`), and `/api/mcp`'s tool calls to PostHog (`mcp_analytics`).

pub mod attributes;
pub mod config;
pub mod gauges;
pub mod mcp_analytics;
pub mod otel;
pub mod pass;
pub mod subscriber;
