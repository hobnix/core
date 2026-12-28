//! Live state of the daemon (ADR 0026, hobnix/core#1341 step 5b): what the collector reads and in which order. Pure, no I/O but the
//! text of the tables it is given; the scheduler that runs the reads is in `hobnix-daemon`.

pub mod events;
pub mod extensions;
pub mod rules;
pub mod settings;
pub mod topics;
pub mod view;
