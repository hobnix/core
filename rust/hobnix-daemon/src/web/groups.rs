//! The route groups and the setting that moves them to Rust (ADR 0037 rules 4 and 6, setting `webRustRoutes`): a group that is not
//! listed is forwarded to `web-serve.py`. Sign-in leads the way back: a group after sign-in is never in Rust while sign-in is in Python.

use std::fmt;

/// The groups in the order they move (#1429 to #1433; the names of #1431 Q5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    /// Static files, `/theme.css`, `/favicon.svg`, `/api/hello` (#1429).
    Skeleton,
    /// Sign-in, sessions, roles and API tokens (#1430).
    Signin,
    /// The allowlisted reads (#1431).
    Reads,
    /// Plans and changes (#1431).
    Changes,
    /// Events and live updates (#1431).
    Events,
    /// The streams of jobs, logs and the network map, and the browser terminal (#1432). The VM console stays with web-serve.py until its
    /// viewer exists (ADR 0037 rule 6).
    Streams,
    /// The remaining routes and background threads (#1433).
    Rest,
}

impl Group {
    /// Every group, in order.
    const ALL: [Group; 7] = [
        Group::Skeleton,
        Group::Signin,
        Group::Reads,
        Group::Changes,
        Group::Events,
        Group::Streams,
        Group::Rest,
    ];

    /// The name in the setting.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Group::Skeleton => "skeleton",
            Group::Signin => "signin",
            Group::Reads => "reads",
            Group::Changes => "changes",
            Group::Events => "events",
            Group::Streams => "streams",
            Group::Rest => "rest",
        }
    }

    /// True when Rust has the routes of this group in this build: the skeleton (#1429 step 6), sign-in (#1430 step 5), the reads (#1431 step 4), the changes (#1431 step 5), the events with the live posts (#1431 step 6c) and the streams with the terminal (#1432).
    fn is_built(self) -> bool {
        matches!(
            self,
            Group::Skeleton
                | Group::Signin
                | Group::Reads
                | Group::Changes
                | Group::Events
                | Group::Streams
        )
    }
}

/// Why the setting is refused; `hobnixd web` does not start then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GroupError {
    /// A name that is no group.
    Unknown(String),
    /// A group after sign-in, listed without sign-in (rule 4).
    NeedsSignin(&'static str),
    /// A group whose routes Rust does not have yet.
    NotBuilt(&'static str),
}

impl fmt::Display for GroupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GroupError::Unknown(name) => write!(f, "{name:?} is not a route group"),
            GroupError::NeedsSignin(name) => {
                write!(
                    f,
                    "{name} is listed without signin; a group after signin needs signin in Rust too"
                )
            }
            GroupError::NotBuilt(name) => write!(f, "{name} has no Rust routes in this version"),
        }
    }
}

impl std::error::Error for GroupError {}

/// The groups that Rust serves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Groups(Vec<Group>);

impl Groups {
    /// True when Rust serves `group`.
    pub(crate) fn contains(&self, group: Group) -> bool {
        self.0.contains(&group)
    }

    /// The names, comma separated, for the start line (`-` for none).
    pub(crate) fn names(&self) -> String {
        if self.0.is_empty() {
            return "-".to_string();
        }
        self.0
            .iter()
            .map(|group| group.name())
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Checks the setting: every name is a group, no group after sign-in without sign-in, and each group is built.
///
/// # Errors
/// The first name that breaks one of these, in that order of checks.
pub(crate) fn parse(names: &[String]) -> Result<Groups, GroupError> {
    let mut groups = Vec::new();
    for name in names {
        let found = Group::ALL.into_iter().find(|group| group.name() == name);
        let Some(group) = found else {
            return Err(GroupError::Unknown(name.clone()));
        };
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    groups.sort_unstable();
    if !groups.contains(&Group::Signin)
        && let Some(later) = groups.iter().find(|group| **group > Group::Signin)
    {
        return Err(GroupError::NeedsSignin(later.name()));
    }
    if let Some(missing) = groups.iter().find(|group| !group.is_built()) {
        return Err(GroupError::NotBuilt(missing.name()));
    }
    Ok(Groups(groups))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(names: &[&str]) -> Result<Groups, GroupError> {
        parse(&names.iter().map(ToString::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn none_and_the_skeleton_are_taken() {
        assert_eq!(parsed(&[]).unwrap().names(), "-");
        assert_eq!(
            parsed(&["skeleton", "skeleton"]).unwrap(),
            Groups(vec![Group::Skeleton])
        );
        assert_eq!(parsed(&["skeleton"]).unwrap().names(), "skeleton");
    }

    #[test]
    fn an_unknown_name_is_refused() {
        for name in ["static", "", "Skeleton", " skeleton"] {
            assert_eq!(
                parsed(&["skeleton", name]),
                Err(GroupError::Unknown(name.to_string()))
            );
        }
    }

    #[test]
    fn a_group_after_signin_without_signin_is_refused() {
        assert_eq!(
            parsed(&["skeleton", "reads"]),
            Err(GroupError::NeedsSignin("reads"))
        );
        assert_eq!(parsed(&["rest"]), Err(GroupError::NeedsSignin("rest")));
    }

    #[test]
    fn a_group_that_is_not_built_is_refused() {
        assert_eq!(parsed(&["reads"]), Err(GroupError::NeedsSignin("reads")));
        assert_eq!(
            parsed(&["signin", "rest"]),
            Err(GroupError::NotBuilt("rest"))
        );
        assert_eq!(
            parsed(&[
                "skeleton", "signin", "reads", "changes", "events", "streams", "rest"
            ]),
            Err(GroupError::NotBuilt("rest"))
        );
    }

    #[test]
    fn streams_follow_events_and_need_signin() {
        let all = [
            "skeleton", "signin", "reads", "changes", "events", "streams",
        ];
        assert_eq!(parsed(&all).unwrap().names(), all.join(","));
        assert_eq!(
            parsed(&["streams"]),
            Err(GroupError::NeedsSignin("streams"))
        );
    }

    #[test]
    fn signin_is_taken_with_or_without_the_skeleton() {
        assert_eq!(parsed(&["signin"]).unwrap().names(), "signin");
        assert_eq!(
            parsed(&["signin", "skeleton"]).unwrap().names(),
            "skeleton,signin"
        );
    }

    #[test]
    fn every_group_has_its_own_name_in_order() {
        let names: Vec<_> = Group::ALL.iter().map(|group| group.name()).collect();
        assert_eq!(
            names,
            [
                "skeleton", "signin", "reads", "changes", "events", "streams", "rest"
            ]
        );
        assert!(Group::ALL.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
