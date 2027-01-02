//! `gateway routes`: `kind host path target file`.

use super::row;
use super::server::Server;

pub(super) fn lines(server: &Server<'_>) -> String {
    let mut lines = String::new();
    let managed = [
        ("local", server.files.local_routes()),
        ("public", server.files.public_routes()),
    ];
    for (kind, routes) in managed {
        for [host, path, target, file] in &routes {
            row(&mut lines, &[kind, host, path, target, file]);
        }
    }
    for (file, head) in server.files.passthrough() {
        // the value of the last `<key>=` that follows a blank in the first line
        let value = |key: &str| {
            let start = format!(" {key}=");
            let (_, rest) = head.rsplit_once(&start)?;
            rest.split(' ').next().filter(|value| !value.is_empty())
        };
        let address = value("address").map(|address| {
            value("https").map_or_else(|| address.to_string(), |port| format!("{address}:{port}"))
        });
        let domain = value("domain").unwrap_or("-");
        let target = address.as_deref().unwrap_or("-");
        row(&mut lines, &["passthrough", domain, "-", target, file]);
    }
    // the routers of the web interface exist only while webUi is on
    if let Some(domain) = server.domain.as_ref().filter(|_| server.has_web_ui()) {
        let target = format!("http://127.0.0.1:{}", server.web_port());
        row(
            &mut lines,
            &["base", domain, "/", &target, "00-hs-base.yml"],
        );
    }
    if server.public_port("https") != "0" {
        row(
            &mut lines,
            &["base", "*", "-", "127.0.0.1:1", "00-hs-base.yml"],
        );
    }
    for file in server.files.unmanaged() {
        row(&mut lines, &["unmanaged", "-", "-", "-", file]);
    }
    lines
}
