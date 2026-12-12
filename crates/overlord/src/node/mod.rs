//! Distributed Overlord's nodes, central side (docs/design/distributed-overlord): enrollment ([`enroll`]) and the
//! registry of enrolled nodes and their keys ([`registry`]).

pub mod enroll;
pub mod registry;

#[cfg(test)]
mod tests;
