//! The background core of SSH Helper: SSH pool, encrypted vault, approval
//! queue, command guard and the local HTTP MCP server.

pub mod activity;
pub mod alias;
pub mod approvals;
pub mod capture;
pub mod chip;
pub mod core;
pub mod deadline;
pub mod errors;
pub mod hostkey;
pub mod icon;
pub mod install;
pub mod jsre;
pub mod keys;
pub mod mcp;
pub mod policy;
pub mod pool;
pub mod redact;
pub mod service;
pub mod sshconfig;
pub mod terminal;
pub mod tools;
pub mod transfer;
pub mod vault;
