//! Simulation for DeuteriumCAD on a voxel finite-element grid: linear static
//! stress, modal (natural frequencies), steady-state thermal, and topology
//! optimisation. A body's tessellation is filled with cubic 8-node
//! elements ([`grid::Grid::voxelize`]); boundary conditions act on the
//! surface nodes near chosen faces. Solves are matrix-free, parallel and
//! deterministic.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop)]

pub mod fem;
pub mod generative;
pub mod grid;
pub mod lattice;
pub mod progress;
pub mod studies;
pub mod topo;

pub use generative::{FaceLoad, GenerativeSetup, Outcome, area_normal, generate, generate_with};
pub use grid::{Grid, Tri};
pub use lattice::{LatticeKind, lattice_field, lattice_value};
pub use progress::{Progress, Stage};
pub use studies::{
    Convection, Elastic, Load, ModalResult, StaticResult, ThermalResult, solve_modal, solve_static,
    solve_thermal,
};
pub use topo::{
    TopoParams, TopoResult, density_mesh, iso_mesh, optimize, optimize_pinned, optimize_watched,
};

/// Errors from a simulation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SimError {
    /// Nothing to simulate.
    #[error("{0}")]
    Empty(String),
    /// The study is not set up to be solvable.
    #[error("{0}")]
    Setup(String),
    /// The solver failed.
    #[error("{0}")]
    Solver(String),
    /// Stopped through [`Progress::cancel`].
    #[error("cancelled")]
    Cancelled,
}

/// Result alias.
pub type SimResult<T> = Result<T, SimError>;

#[cfg(test)]
mod tests;
