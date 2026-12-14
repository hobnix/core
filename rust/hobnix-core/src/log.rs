//! One-line structured log events for stderr; journald reads the `<P>` prefix.

/// How serious a log line is. The most serious sorts first, so "at most this chatty" is a `<=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Something failed.
    Error,
    /// Something is wrong that someone should look at.
    Warn,
    /// A fact about the normal course of work.
    Info,
    /// Detail for whoever looks for a fault.
    Debug,
}

impl Level {
    /// Syslog priority.
    pub fn priority(self) -> u8 {
        match self {
            Level::Error => 3,
            Level::Warn => 4,
            Level::Info => 6,
            Level::Debug => 7,
        }
    }

    /// The level named `error`, `warn`, `info` or `debug`, in any case and with space around it; None for any other text.
    pub fn parse(text: &str) -> Option<Level> {
        match text.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Level::Error),
            "warn" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            _ => None,
        }
    }
}

/// True when an event of `level` should be written under maximum `max`.
pub fn enabled(level: Level, max: Level) -> bool {
    level <= max
}

const SENSITIVE: [&str; 6] = ["password", "passwd", "secret", "token", "key", "passphrase"];

fn is_sensitive(key: &str) -> bool {
    let lowered = key.to_ascii_lowercase();
    SENSITIVE.iter().any(|word| lowered.contains(word))
}

fn quote(value: &str) -> String {
    let needs = value.is_empty()
        || value.chars().any(|character| {
            character.is_whitespace() || character == '"' || character == '=' || character == '\\'
        });
    if !needs {
        return value.to_string();
    }
    let mut out = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

/// `<P>event key=value ...`, always a single line.
pub fn format(level: Level, event: &str, fields: &[(&str, &str)]) -> String {
    let mut line = format!(
        "<{}>{}",
        level.priority(),
        event.replace(['\n', '\r', ' ', '=', '\t', '"'], "_")
    );
    for (name, value) in fields {
        line.push(' ');
        line.push_str(&name.replace(['\n', '\r', '\t', ' ', '=', '"'], "_"));
        line.push('=');
        if is_sensitive(name) {
            line.push_str("***");
        } else {
            line.push_str(&quote(value));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priorities() {
        assert_eq!(Level::Error.priority(), 3);
        assert_eq!(Level::Warn.priority(), 4);
        assert_eq!(Level::Info.priority(), 6);
        assert_eq!(Level::Debug.priority(), 7);
    }

    #[test]
    fn enabled_levels() {
        assert!(enabled(Level::Error, Level::Info));
        assert!(enabled(Level::Info, Level::Info));
        assert!(!enabled(Level::Debug, Level::Info));
    }

    #[test]
    fn parse_levels() {
        assert_eq!(Level::parse("DEBUG"), Some(Level::Debug));
        assert_eq!(Level::parse("nope"), None);
    }

    #[test]
    fn plain_line() {
        assert_eq!(
            format(Level::Info, "start", &[("pool", "tank")]),
            "<6>start pool=tank"
        );
    }

    #[test]
    fn quoting() {
        let line = format(
            Level::Warn,
            "e",
            &[("a", "x y"), ("b", "q\"r"), ("c", "k=v")],
        );
        assert_eq!(line, "<4>e a=\"x y\" b=\"q\\\"r\" c=\"k=v\"");
    }

    #[test]
    fn one_line() {
        let line = format(Level::Error, "e", &[("m", "a\nb")]);
        assert!(!line.contains('\n'));
        assert!(line.contains("a\\nb"));
    }

    #[test]
    fn redaction() {
        let line = format(
            Level::Info,
            "e",
            &[
                ("Password", "p1"),
                ("api_token", "t"),
                ("SSH_KEY", "k"),
                ("name", "n"),
            ],
        );
        assert_eq!(line, "<6>e Password=*** api_token=*** SSH_KEY=*** name=n");
    }
}
