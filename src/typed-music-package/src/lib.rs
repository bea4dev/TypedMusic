//! TypedMusic projects: `typed-music.toml`, packages from git, and `typed-music.lock`.
//!
//! A project is a directory with a [manifest](manifest): its name, the language
//! version it is written for, and its dependencies -- git repositories with semver
//! requirements, and `std`, which can be pinned like any other. Its modules import a
//! dependency's modules as `@name/module`.
//!
//! - [`agents`]: the `AGENTS.md` and `CLAUDE.md` that tell AI agents how to work here.
//! - [`commands`]: what `typed-music init`, `add`, `fetch` and `update` do. Only these
//!   touch the network, and only when asked.
//! - [`resolve`]: which versions are taken: minimal version selection.
//! - [`Project`]: the project as the checker and the editor see it, from the manifest,
//!   the lock and the [cache] alone, with a [`ProjectLoader`] for its modules.
//! - [`remote`]: the `git` command, and an in-memory stand-in for tests.

pub mod agents;
pub mod cache;
pub mod commands;
pub mod lock;
pub mod manifest;
pub mod project;
pub mod remote;
pub mod resolve;
pub mod version;

pub use cache::cache_root;
pub use lock::Lock;
pub use manifest::{LOCK, MANIFEST, Manifest};
pub use project::{Project, ProjectLoader, Stamp};
pub use remote::{Git, Remote};
