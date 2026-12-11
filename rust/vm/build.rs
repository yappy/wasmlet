use std::{path::Path, process::Command};

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    Some(stdout.trim_end().to_owned()).filter(|value| !value.is_empty())
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    for entry in ["HEAD", "refs/heads", "refs/tags", "packed-refs", "shallow"] {
        if let Some(path) = git(&["rev-parse", "--path-format=absolute", "--git-path", entry])
            && Path::new(&path).exists()
        {
            println!("cargo::rerun-if-changed={path}");
        }
    }

    let version = git(&["describe", "--always"]);
    println!(
        "cargo::rustc-env=REPO_GIT_VERSION={}",
        version.as_deref().unwrap_or("unknown")
    );
    if let Some(date) = git(&["show", "-s", "--format=%ci", "HEAD"]) {
        println!("cargo::rustc-env=REPO_GIT_COMMIT_DATE={date}");
    }
}
