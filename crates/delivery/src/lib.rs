//! Delivery to agents: a small program without a model that runs beside the window. It starts the tracker, tells agents
//! what is done with their messages, tells the user what waits for them while no window is looked at, plays the sounds and
//! keeps the computer awake. `README.md` says how it fits together.

pub mod awake;
pub mod desktop;
pub mod files;
pub mod harness;
pub mod http;
pub mod keeper;
pub mod letters;
pub mod memory;
pub mod notices;
pub mod policy;
pub mod service;
pub mod sounds;
pub mod tell;
pub mod tracker;
pub mod windows;
