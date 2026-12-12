//! Delete a git branch only when its changes are already in the target
//! branch, by a regular merge or by a squash merge.

pub mod cli;
pub mod delete;
pub mod git;
pub mod merge_check;
