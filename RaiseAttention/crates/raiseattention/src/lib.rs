//! RaiseAttention: where haven't you caught your exceptions?
//!
//! source goes through four steps, one module each:
//!
//! ```text
//! extract   a file to its skeleton: functions, names, calls, raises, handlers
//! link      skeletons to a call graph, placing every name it can
//! flow      what escapes each function, and what's never caught on some way out
//! report    findings as text or json
//! ```
//!
//! `know` is what code we can't read raises, `world` is the project on disk,
//! and `lsp` is all of it again on every keystroke. docs/MODEL.md has the why

pub mod docstring;
pub mod extract;
pub mod flow;
pub mod ir;
pub mod know;
pub mod link;
pub mod lsp;
pub mod report;
pub mod world;
