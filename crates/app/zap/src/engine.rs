//! What the engines in processes of their own share (docs 11, "Out-of-process engines"): running a program once
//! ([`process`]) and keeping its results on disk ([`store`]). [`crate::sim`] and [`crate::cad`] build on it.

pub(crate) mod process;
pub(crate) mod store;
