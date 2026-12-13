//! The 429 watch's two settings, import-free so the settings table can name them.

/// on: overlordd reads Mimic's /status and /requests (control API on this host, else gateway) every five minutes,
/// read-only.
pub const MAC_SETTING: &str = "anthropic429.mimic";
pub const MAC_CHOICES: [&str; 2] = ["on", "off"];
pub const MAC_DEFAULT: &str = "on";

/// Minutes without a 429 on an account before its next 429 opens a new episode.
pub const COOLDOWN_SETTING: &str = "anthropic429.cooldown_minutes";
pub const COOLDOWN_DEFAULT: i64 = 15;
pub const COOLDOWN_MIN: i64 = 5;
