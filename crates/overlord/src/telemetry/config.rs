//! overlordd's OpenTelemetry settings, host-wide rows of `overlordd.json` named after the
//! `OTel` SDK's own environment variables, and the exporters' headers, a secret. Read once, when overlordd starts.

use std::collections::BTreeMap;

use overlord_core::json::repr;
use overlord_core::{Env, Error};

use crate::config::daemon::daemon_setting;
use crate::secrets::{OVERLORD_SECRETS, read_secret};

/// The OTLP protocols the spec names (`OTEL_EXPORTER_OTLP_PROTOCOL`), its default first.
pub const OTEL_PROTOCOLS: [&str; 3] = ["http/protobuf", "http/json", "grpc"];
pub const OTEL_SERVICE_DEFAULT: &str = "overlord";
pub const OTEL_RATIO_DEFAULT: &str = "1";

/// The spec's default endpoint per protocol: 4318 for HTTP, 4317 for gRPC.
pub fn default_endpoint(protocol: &str) -> &'static str {
    if protocol == "grpc" {
        "http://localhost:4317"
    } else {
        "http://localhost:4318"
    }
}

/// The settings as overlordd starts with them.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryConfig {
    /// Without a trailing `/`.
    pub endpoint: String,
    pub protocol: String,
    pub service_name: String,
    pub sample_ratio: f64,
    pub headers: BTreeMap<String, String>,
    /// `otel.logs`: overlord's log lines, free text, exported as OTLP log records. Off unless opted in.
    pub logs: bool,
}

pub fn check_switch(id: &str, v: &str) -> Result<(), Error> {
    if v == "on" || v == "off" {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "{id} takes on or off, not {}",
            repr(v)
        )))
    }
}

pub fn check_endpoint(v: &str) -> Result<(), Error> {
    // `new URL(v)`: a scheme, `:`, then something; only http and https pass on.
    let scheme = v
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .filter(|s| {
            s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        });
    let Some(scheme) = scheme else {
        return Err(Error::refused(format!(
            "otel.endpoint takes a URL (http://host:port), not {}",
            repr(v)
        )));
    };
    let rest = v.get(scheme.len() + 1..).unwrap_or("");
    let host_part = rest.strip_prefix("//").unwrap_or("");
    if matches!(scheme.as_str(), "http" | "https") && host_part.is_empty() {
        return Err(Error::refused(format!(
            "otel.endpoint takes a URL (http://host:port), not {}",
            repr(v)
        )));
    }
    if scheme != "http" && scheme != "https" {
        return Err(Error::refused(format!(
            "otel.endpoint takes an http or https URL, not {}",
            repr(v)
        )));
    }
    Ok(())
}

pub fn check_protocol(v: &str) -> Result<(), Error> {
    if OTEL_PROTOCOLS.contains(&v) {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "otel.protocol takes {}; not {}",
            OTEL_PROTOCOLS.join(", "),
            repr(v)
        )))
    }
}

pub fn check_service_name(v: &str) -> Result<(), Error> {
    if v.trim().is_empty() {
        Err(Error::refused("otel.service.name takes a name, not blanks"))
    } else {
        Ok(())
    }
}

fn ratio_of(v: &str) -> Option<f64> {
    let t = v.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
}

pub fn check_ratio(v: &str) -> Result<(), Error> {
    ratio_of(v).map(|_| ()).ok_or_else(|| {
        Error::refused(format!(
            "otel.sample_ratio takes a number from 0 to 1, not {}",
            repr(v)
        ))
    })
}

/// `decodeURIComponent`: `%XX` sequences as UTF-8; a malformed one refused.
fn percent_decode(text: &str) -> Result<String, Error> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hex = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| {
                    Error::refused("the OTLP headers secret holds a malformed % escape")
                })?;
            out.push(hex);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out)
        .map_err(|_| Error::refused("the OTLP headers secret holds a malformed % escape"))
}

/// `OTEL_EXPORTER_OTLP_HEADERS`' format: `k=v` pairs joined by commas, each side percent-encoded.
pub fn parse_headers(raw: &str) -> Result<BTreeMap<String, String>, Error> {
    let mut out = BTreeMap::new();
    for pair in raw.split(',') {
        match pair.find('=') {
            Some(at) if at > 0 => {
                let name = percent_decode(pair.get(..at).unwrap_or("").trim())?;
                let value = percent_decode(pair.get(at + 1..).unwrap_or("").trim())?;
                out.insert(name, value);
            }
            _ if pair.trim().is_empty() => {}
            _ => {
                return Err(Error::refused(
                    "the OTLP headers secret takes k=v pairs joined by commas",
                ));
            }
        }
    }
    Ok(out)
}

/// The settings as overlordd starts with them; none when `otel.enabled` is not `on`, before any other read.
pub fn telemetry_config(env: &Env, now: f64) -> Result<Option<TelemetryConfig>, Error> {
    if daemon_setting(env, "OVERLORD_OTEL_ENABLED")?.as_deref() != Some("on") {
        return Ok(None);
    }
    let protocol = daemon_setting(env, "OTEL_EXPORTER_OTLP_PROTOCOL")?
        .unwrap_or_else(|| OTEL_PROTOCOLS[0].to_owned());
    check_protocol(&protocol)?;
    let endpoint = daemon_setting(env, "OTEL_EXPORTER_OTLP_ENDPOINT")?
        .unwrap_or_else(|| default_endpoint(&protocol).to_owned());
    check_endpoint(&endpoint)?;
    let service_name = daemon_setting(env, "OTEL_SERVICE_NAME")?
        .unwrap_or_else(|| OTEL_SERVICE_DEFAULT.to_owned());
    check_service_name(&service_name)?;
    let ratio = daemon_setting(env, "OTEL_TRACES_SAMPLER_ARG")?
        .unwrap_or_else(|| OTEL_RATIO_DEFAULT.to_owned());
    check_ratio(&ratio)?;
    let logs = daemon_setting(env, "OVERLORD_OTEL_LOGS")?.unwrap_or_else(|| "off".to_owned());
    check_switch("otel.logs", &logs)?;
    let raw = read_secret(env, &OVERLORD_SECRETS.otel_headers, now)?.unwrap_or_default();
    Ok(Some(TelemetryConfig {
        endpoint: endpoint.trim_end_matches('/').to_owned(),
        headers: parse_headers(&raw)?,
        logs: logs == "on",
        protocol,
        sample_ratio: ratio_of(&ratio).unwrap_or(1.0),
        service_name,
    }))
}
