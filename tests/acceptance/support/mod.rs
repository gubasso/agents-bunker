//! The helpers of the tests: the fixture that starts the program, and a fake or
//! a real server for each outside service.

pub mod agent;
pub mod broken;
pub mod fixture;
pub mod forge;
pub mod http;
pub mod issuer;
pub mod links;
pub mod memory;
pub mod process;
pub mod raw;
pub mod secure;
pub mod service;
pub mod ssh;
pub mod storage;
pub mod terminal;
pub mod x_server;

pub use fixture::Fixture;
pub use process::until;
