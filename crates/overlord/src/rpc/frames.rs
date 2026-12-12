//! The cap on a line read from an omp child's stdout (through [`overlord_core::lines::LineReader`]), in bytes.

/// The longest line read from a child's stdout or stderr.
pub const FRAME_MAX: usize = 1 << 20;
