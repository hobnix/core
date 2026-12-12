//! `hobnix registry` against the shell dispatcher: the same text as `hs sys registry` for the core rows.

use std::io;
use std::path::PathBuf;
use std::process::{Command, Output};

fn scripts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts")
}

fn hobnix(args: &[&str], registry: Option<&str>) -> io::Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hobnix"));
    command
        .args(args)
        .env_remove("HOBNIX_LOG")
        .env_remove("HS_REGISTRY")
        .env("HS_SCRIPTS", scripts());
    if let Some(path) = registry {
        command.env("HS_REGISTRY", path);
    }
    command.output()
}

#[test]
fn it_prints_what_the_shell_dispatcher_prints() -> io::Result<()> {
    let empty = std::env::temp_dir().join(format!("hobnix-registry-{}", std::process::id()));
    std::fs::create_dir_all(&empty)?;
    let shell = Command::new("bash")
        .arg(scripts().join("lib/hs.sh"))
        .args(["sys", "registry"])
        .env("HS_PACKAGES_DIR", &empty)
        .env("HS_CALLER", "test")
        .output()?;
    std::fs::remove_dir_all(&empty)?;
    assert_eq!(shell.status.code(), Some(0));
    let rust = hobnix(&["registry"], None)?;
    assert_eq!(rust.status.code(), Some(0));
    assert_eq!(rust.stdout, shell.stdout);
    assert!(rust.stderr.is_empty());
    Ok(())
}

#[test]
fn an_argument_is_refused() -> io::Result<()> {
    let o = hobnix(&["registry", "extra"], None)?;
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    Ok(())
}

#[test]
fn a_missing_file_is_missing() -> io::Result<()> {
    let o = hobnix(&["registry"], Some("/nonexistent/registry.tsv"))?;
    assert_eq!(o.status.code(), Some(2));
    assert!(o.stdout.is_empty());
    Ok(())
}
