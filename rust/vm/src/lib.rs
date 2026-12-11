pub mod jvm;

/// Git description of the source used to build wasmlet.
pub const GIT_VERSION: &str = env!("REPO_GIT_VERSION");

/// Committer date of the HEAD commit used to build wasmlet, when available.
pub const GIT_COMMIT_DATE: Option<&str> = option_env!("REPO_GIT_COMMIT_DATE");

#[cfg(test)]
#[path = "../../fixtures/class_files.rs"]
mod res;
