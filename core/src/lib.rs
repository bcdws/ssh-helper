//! The background core of SSH Helper: SSH pool, encrypted vault, approval
//! queue, command guard and the local HTTP MCP server.

pub mod alias;
pub mod capture;
pub mod deadline;
pub mod errors;
pub mod hostkey;
pub mod jsre;
pub mod keys;
pub mod policy;
pub mod pool;
pub mod redact;
pub mod transfer;
pub mod vault;
