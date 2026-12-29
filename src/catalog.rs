//! The catalog: what the program knows about each service, tool, and agent. The
//! knowledge of a product is only in the TOML files, and never in this code.

pub mod check;
pub mod entries;
pub mod types;
