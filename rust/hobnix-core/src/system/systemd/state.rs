//! The state of many units in one call: `systemctl show -p Id -p LoadState -p ActiveState -p Result -p ExecMainStatus -- <units>`,
//! which answers with one block of `key=value` lines per unit, the blocks apart by an empty line (#1341, the job monitor).

/// The `ActiveState` of a unit, as systemd names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveState {
    /// `active`.
    Active,
    /// `activating`.
    Activating,
    /// `reloading`.
    Reloading,
    /// `deactivating`.
    Deactivating,
    /// `inactive`: stopped, or not loaded at all.
    Inactive,
    /// `failed`.
    Failed,
    /// Another word: a newer systemd may know more. It counts as alive, as an answer that cannot be told is never a dead job.
    Other,
}

impl ActiveState {
    /// The state systemd names with `word`.
    pub fn parse(word: &str) -> ActiveState {
        match word {
            "active" => ActiveState::Active,
            "activating" => ActiveState::Activating,
            "reloading" => ActiveState::Reloading,
            "deactivating" => ActiveState::Deactivating,
            "inactive" => ActiveState::Inactive,
            "failed" => ActiveState::Failed,
            _ => ActiveState::Other,
        }
    }

    /// Whether the unit still runs or may run: anything but `inactive` and `failed`. A unit that reloads or stops during a switch
    /// is alive.
    pub fn is_alive(self) -> bool {
        match self {
            ActiveState::Inactive | ActiveState::Failed => false,
            ActiveState::Active
            | ActiveState::Activating
            | ActiveState::Reloading
            | ActiveState::Deactivating
            | ActiveState::Other => true,
        }
    }
}

/// What systemd says about one unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitState {
    /// The unit as it was asked for (`hs-job-…`, without `.service` when it was asked without).
    pub name: String,
    /// Whether it runs.
    pub active: ActiveState,
    /// systemd's `Result` (`success`, `exit-code`, `signal` …); None when it gave none.
    pub result: Option<String>,
    /// The exit status of the unit's main program (`ExecMainStatus`); None when systemd no longer has the unit (`LoadState`
    /// `not-found`), as it then says 0 for a program that never ended there.
    pub main_status: Option<i32>,
}

impl UnitState {
    /// Whether the unit still runs or may run ([`ActiveState::is_alive`]).
    pub fn is_alive(&self) -> bool {
        self.active.is_alive()
    }
}

/// The properties asked for, as arguments of `systemctl show`.
pub(super) const PROPERTIES: [&str; 10] = [
    "-p",
    "Id",
    "-p",
    "LoadState",
    "-p",
    "ActiveState",
    "-p",
    "Result",
    "-p",
    "ExecMainStatus",
];

/// Whether systemd's `id` is the unit asked for as `asked`: systemd adds `.service` to a name without a type.
fn same_unit(asked: &str, id: &str) -> bool {
    id == asked || id.strip_suffix(".service") == Some(asked)
}

/// One block of `key=value` lines as a state, named as `asked` names it; None when the block has no `Id` or `ActiveState`.
fn block_state(block: &[(&str, &str)], asked: &[&str]) -> Option<UnitState> {
    let value = |key: &str| {
        block
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| *value)
    };
    let id = value("Id")?;
    let name = asked.iter().find(|unit| same_unit(unit, id))?;
    let active = ActiveState::parse(value("ActiveState")?);
    let loaded = value("LoadState") != Some("not-found");
    Some(UnitState {
        name: (*name).to_string(),
        active,
        result: value("Result")
            .filter(|result| !result.is_empty())
            .map(str::to_string),
        main_status: value("ExecMainStatus")
            .filter(|_| loaded)
            .and_then(|status| status.parse().ok()),
    })
}

/// The states in the output of `systemctl show` for the units `asked`; a block of a unit not asked for, or without `Id` or
/// `ActiveState`, is left out, so a unit may have no state: its state is unknown then.
pub(super) fn parse_states(output: &str, asked: &[&str]) -> Vec<UnitState> {
    let mut states = Vec::new();
    let mut block: Vec<(&str, &str)> = Vec::new();
    for line in output.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if let Some(state) = block_state(&block, asked) {
                states.push(state);
            }
            block.clear();
        } else if let Some(pair) = line.split_once('=') {
            block.push(pair);
        }
    }
    states
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As systemd 25x prints it: a unit that was collected, one that failed with exit status 3, one that runs.
    const RECORDED: &str = "Id=hs-job-gone.service\nLoadState=not-found\nActiveState=inactive\nResult=success\nExecMainStatus=0\n\n\
Id=hs-job-failed.service\nLoadState=loaded\nActiveState=failed\nResult=exit-code\nExecMainStatus=3\n\n\
Id=hs-job-alive.service\nLoadState=loaded\nActiveState=active\nResult=success\nExecMainStatus=0\n";

    #[test]
    fn each_block_is_the_state_of_the_unit_asked_for() {
        let asked = ["hs-job-gone", "hs-job-failed", "hs-job-alive.service"];
        let states = parse_states(RECORDED, &asked);
        assert_eq!(
            states,
            [
                UnitState {
                    name: "hs-job-gone".to_string(),
                    active: ActiveState::Inactive,
                    result: Some("success".to_string()),
                    main_status: None,
                },
                UnitState {
                    name: "hs-job-failed".to_string(),
                    active: ActiveState::Failed,
                    result: Some("exit-code".to_string()),
                    main_status: Some(3),
                },
                UnitState {
                    name: "hs-job-alive.service".to_string(),
                    active: ActiveState::Active,
                    result: Some("success".to_string()),
                    main_status: Some(0),
                },
            ]
        );
        assert_eq!(
            states.iter().map(UnitState::is_alive).collect::<Vec<_>>(),
            [false, false, true]
        );
    }

    #[test]
    fn a_block_not_asked_for_or_without_a_state_is_left_out() {
        let output = concat!(
            "Id=other.service\nActiveState=inactive\n\n",
            "Id=hs-job-a.service\nResult=success\n"
        );
        assert!(parse_states(output, &["hs-job-a"]).is_empty());
        assert!(parse_states("", &["hs-job-a"]).is_empty());
    }

    #[test]
    fn a_unit_that_reloads_or_stops_or_is_unknown_is_alive() {
        for word in ["activating", "reloading", "deactivating", "maintenance"] {
            assert!(ActiveState::parse(word).is_alive(), "{word}");
        }
        assert!(!ActiveState::parse("inactive").is_alive());
        assert!(!ActiveState::parse("failed").is_alive());
    }
}
