use super::check::{Stated, rows_of};
use super::server::Server;
use super::*;

fn server() -> Server {
    Server {
        memory: Some((16 << 30, 8 << 30)),
        disk_free: Some(100 << 30),
        disk_total: Some(200 << 30),
        graphics: None,
        has_docker: Some(false),
        has_tailscale: true,
    }
}

fn verdict(ram_mb: &str, disk_gb: &str, needs: &str) -> &'static str {
    let stated = Stated {
        needs,
        ram_mb,
        disk_gb,
        uses_gpu: false,
    };
    rows_of(Some(&stated), false, &server()).0
}

#[test]
fn the_first_verdict_that_applies_counts() {
    assert_eq!(verdict("1024", "10", "-"), "fits");
    assert_eq!(verdict("12000", "10", "-"), "note");
    assert_eq!(verdict("99999", "10", "-"), "no");
    assert_eq!(verdict("1024", "10", "quantum"), "no");
    assert_eq!(verdict("1024", "10", "share,docker"), "note");
    assert_eq!(verdict("-", "-", "-"), "unstated");
    assert_eq!(verdict("?", "10", "-"), "unknown");
    assert_eq!(rows_of(None, false, &server()).0, "unknown");
}

#[test]
fn an_absurd_size_is_too_big_and_does_not_wrap() {
    assert_eq!(verdict("999999999999999999", "1", "-"), "no");
    assert_eq!(verdict("1", "999999999999999999", "-"), "no");
}

#[test]
fn only_apps_that_are_not_installed_are_checked() {
    let market = "a\trecipe\tofficial\t1\t-\tnew\tno\tgeneric\tA\n\
                  b\trecipe\tofficial\t1\t1\tcurrent\tno\tgeneric\tB\n\
                  c\textension\tofficial\t1\t-\tnew\tno\tgeneric\tC\n";
    let names: Vec<&str> = open_apps(market).iter().map(|app| app.name).collect();
    assert_eq!(names, ["a"]);
}
