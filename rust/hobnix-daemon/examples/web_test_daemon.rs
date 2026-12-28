//! For tests/web-side-by-side.sh only, never packaged: the web socket of `hobnixd` alone, without root. It is the daemon's own
//! `web_socket::run`, with the account list from `HS_TEST_PASSWD` so that the user who runs the test counts as `hobnix-web`.

use hobnix_core::system::{Config, Host};
use hobnix_daemon::journal::Journal;
use hobnix_daemon::supervisor::{SHUTDOWN_DEADLINE, StopSignals, Supervisor};
use hobnix_daemon::web_socket::{self, Settings};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let config = Config::from_env();
    let journal = Journal::new(config.log_level());
    let passwd = std::env::var_os("HS_TEST_PASSWD").map(PathBuf::from);
    let (Some(settings), Some(passwd)) = (Settings::from_env(), passwd) else {
        return ExitCode::from(2);
    };
    let settings = settings.with_passwd(&passwd);
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    let outcome = runtime.block_on(async {
        let signals = StopSignals::new().ok()?;
        let mut supervisor = Supervisor::new(journal, SHUTDOWN_DEADLINE);
        let host = Host::from_config(&config);
        let shutdown = supervisor.shutdown_token();
        supervisor.spawn(
            "web-socket",
            web_socket::run(settings, host, shutdown, journal),
        );
        Some(supervisor.run(signals.recv()).await)
    });
    runtime.shutdown_timeout(SHUTDOWN_DEADLINE);
    ExitCode::from(outcome.map_or(1, |outcome| outcome.exit_code()))
}
