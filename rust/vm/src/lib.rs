pub mod jvm;

/// Git description of the source used to build wasmlet.
pub const GIT_VERSION: &str = env!("REPO_GIT_VERSION");

#[cfg(test)]
#[path = "../../fixtures/class_files.rs"]
mod res;
