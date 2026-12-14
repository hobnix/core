//! `hobnix registry`: the first four columns of the rows of a registry file. The comparison with the shell dispatcher is tests/registry-rust.sh
//! (the build in the Nix sandbox has no scripts/).

use std::io;
use std::process::{Command, Output};

fn hobnix(args: &[&str], registry: Option<&str>) -> io::Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hobnix"));
    command
        .args(args)
        .env_remove("HOBNIX_LOG")
        .env_remove("HS_REGISTRY")
        .env_remove("HS_SCRIPTS");
    if let Some(path) = registry {
        command.env("HS_REGISTRY", path);
    }
    command.output()
}

#[test]
fn it_prints_the_header_and_the_first_four_columns_of_every_row() -> io::Result<()> {
    let file = std::env::temp_dir().join(format!("hobnix-registry-{}.tsv", std::process::id()));
    std::fs::write(
        &file,
        "# kind\tpath\tscript\targs\thelp\n\nuser\tbackup\tbackup.sh\t-\t-\t-\treads\r\nsys\tsys ct list\trust:ct\t--list\tx\t-\n",
    )?;
    let output = hobnix(&["registry"], file.to_str());
    std::fs::remove_file(&file)?;
    let output = output?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "kind\tpath\tscript\targs\nuser\tbackup\tbackup.sh\t-\nsys\tsys ct list\trust:ct\t--list\n"
    );
    assert!(output.stderr.is_empty());
    Ok(())
}

#[test]
fn an_argument_is_refused() -> io::Result<()> {
    let output = hobnix(&["registry", "extra"], None)?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    Ok(())
}

#[test]
fn a_missing_file_is_missing() -> io::Result<()> {
    let output = hobnix(&["registry"], Some("/nonexistent/registry.tsv"))?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    Ok(())
}
