//! The real `pair::Host`: the account and mount work is remote.sh (shell stays the glue), events go through scripts/lib/event.sh,
//! both reached through the system layer.

use crate::pair::{Host, Inner, Refusal};
use crate::{Secret, system};
use serde_json::Value;

/// `tag<TAB>value` lines of `remote.sh grant`.
fn parse_grant(out: &str, server: &str, share: &str) -> Option<Inner> {
    let get = |tag: &str| {
        out.lines()
            .find_map(|line| {
                line.strip_prefix(tag)
                    .and_then(|rest| rest.strip_prefix('\t'))
            })
            .map(str::to_string)
    };
    Some(Inner {
        server: get("server").unwrap_or_else(|| server.to_string()),
        host: get("host")?,
        share: share.to_string(),
        login: get("login")?,
        domain: get("domain").unwrap_or_default(),
        password: Secret::new(get("password")?),
        hostkey: get("hostkey").unwrap_or_default(),
    })
}

/// The real machine, asked through the system layer.
impl Host for system::Host {
    fn grant(
        &self,
        server: &str,
        share: &str,
        fingerprint: &str,
        bound: bool,
    ) -> Result<Inner, Refusal> {
        let state = if bound { "bound" } else { "free" };
        let args = ["grant", server, share, fingerprint, state];
        match self.scripts().remote(&args, None) {
            Some((0, out)) => parse_grant(&out, server, share).ok_or(Refusal::Unavailable),
            Some((1, _)) => Err(Refusal::Unknown),
            _ => Err(Refusal::Unavailable),
        }
    }

    fn mount(&self, inner: &Inner) -> Result<(), Refusal> {
        let fp = crate::pair::fingerprint(&inner.hostkey).unwrap_or_else(|| "-".to_string());
        let args = [
            "accept-mount",
            &inner.server,
            &inner.host,
            &inner.share,
            &inner.login,
            &inner.domain,
            &fp,
        ];
        // the password goes on stdin, never into the arguments
        let line = Secret::new(format!("{}\n", inner.password.expose()));
        match self.scripts().remote(&args, Some(&line)) {
            Some((0, _)) => Ok(()),
            Some((1, _)) => Err(Refusal::Unknown),
            _ => Err(Refusal::Unavailable),
        }
    }

    fn event(&self, kind: &str, subject: &str, level: &str, payload: &Value) {
        // `-`: a pairing event has no text
        let emitted =
            self.scripts()
                .emit_event(kind, subject, "-", Some(level), Some(&payload.to_string()));
        if emitted.is_err() {
            // The event log is a side record: what it reports has happened, and failing to report it must neither undo nor refuse a
            // pairing. `Host::event` has no way to hand the error on, and this library writes no output.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::SystemErrorKind;
    use crate::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};

    fn host(scripts: FakeScripts) -> (system::Host, Changes) {
        let changes = scripts.changes.clone();
        let host = system::Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(scripts),
        );
        (host, changes)
    }

    fn answering(code: i32) -> FakeScripts {
        FakeScripts {
            remote: Some((
                code,
                "login\tremote-beta\nhost\talpha.local\npassword\tabc\n",
            )),
            ..FakeScripts::default()
        }
    }

    fn inner() -> Inner {
        parse_grant("host\th\nlogin\tl\npassword\thunter2\n", "beta", "media").expect("inner")
    }

    #[test]
    fn the_exit_code_of_remote_sh_says_how_a_grant_went() {
        let grant = |scripts| host(scripts).0.grant("beta", "media", "-", true);
        assert!(grant(answering(0)).is_ok());
        assert!(matches!(grant(answering(1)), Err(Refusal::Unknown)));
        assert!(matches!(grant(answering(3)), Err(Refusal::Unavailable)));
        let late = FakeScripts {
            failure: Some(SystemErrorKind::TimedOut),
            ..answering(0)
        };
        assert!(matches!(grant(late), Err(Refusal::Unavailable)));
    }

    #[test]
    fn a_mount_hands_the_password_to_stdin_only() {
        let (host, changes) = host(answering(0));
        assert!(host.mount(&inner()).is_ok());
        assert_eq!(
            changes.calls(),
            ["remote accept-mount beta h media l  -", "stdin hunter2\n"]
        );
    }

    #[test]
    fn grant_lines_are_read() {
        let i = parse_grant(
            "login\tremote-beta\ndomain\tHOME\nhost\talpha.local\npassword\tabc\nhostkey\tssh-ed25519 AAAA\n",
            "beta",
            "media",
        )
        .unwrap();
        assert_eq!(
            (i.login.as_str(), i.domain.as_str(), i.host.as_str()),
            ("remote-beta", "HOME", "alpha.local")
        );
        assert_eq!(i.password.expose(), "abc");
        assert!(parse_grant("login\tx\n", "beta", "m").is_none());
    }
}
