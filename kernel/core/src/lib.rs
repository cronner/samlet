//! Samlets kerne til brug i selve programmet.
//!
//! Koden er den samme `port.rs`, som rust-anything har prøvet med `record`, `diff` og
//! `gate` i `kernel/rust`. Her indlæses filen direkte, så der kun findes én udgave,
//! og programmet slipper for Node-bindingerne (napi) i sin binær.

#[path = "../../rust/src/port.rs"]
pub mod port;
