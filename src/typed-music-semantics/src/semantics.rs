//! The phases, in the order [`crate::analyze`] runs them.

pub mod check;
pub(crate) mod collect;
pub(crate) mod conformance;
pub(crate) mod consts;
pub mod lookup;
pub mod resolve;
pub mod scope;
