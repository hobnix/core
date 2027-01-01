//! The operations of the core (ADR 0036 OP1 to OP6). Each is declared once, in plain Rust, and front ends reach it only through [`all`] or [`find`].
//! A read implements `Read`, a change implements [`Change`] (OP7 to OP12); a change joins [`all`] with the job start (#1339). The operation types are
//! private to the crate and are named only in [`all`], so one that is missing there is dead code and fails the build.

mod admin;
pub(crate) mod apps;
mod change;
pub(crate) mod changes;
pub(crate) mod config;
pub(crate) mod dc;
mod declaration;
mod dispatch;
pub(crate) mod docker;
mod effect;
pub(crate) mod expiry;
pub(crate) mod hardware;
pub(crate) mod health;
mod input;
pub(crate) mod instance;
pub(crate) mod iso;
pub mod listed;
pub(crate) mod logs;
pub(crate) mod net;
pub(crate) mod notify;
pub(crate) mod overview;
pub mod packaged;
pub(crate) mod parts;
pub(crate) mod pkg;
pub(crate) mod preset;
mod pyformat;
pub(crate) mod rebuild;
pub(crate) mod recipes;
pub(crate) mod release;
mod requester;
pub(crate) mod setup;
pub(crate) mod ssh_key;
pub(crate) mod state;
pub(crate) mod system_updates;
mod token;
pub(crate) mod ups;
pub(crate) mod users;

pub use admin::AdminRefusal;
pub use change::{
    AfterInterrupt, CancelClass, Change, ChangeDeclaration, CredentialName, Danger, JobContext,
    Plan, RunMode, TimeRule,
};
pub use config::{APPLY_SEPARATOR, ConfigRefusal};
pub use declaration::{Caller, Declaration, Role};
pub use dispatch::Answer;
pub use docker::RegistryRefusal;
pub use expiry::{ExpiryRefusal, check_date, check_name, check_renew};
pub use health::{HealthRefusal, check_for, check_id, check_note};
pub use input::{Access, Field, FieldKind, NoInput, Resource, Target};
pub use iso::IsoRefusal;
pub use listed::list;
pub use notify::apply::{NotifyStartError, start_notify};
pub use notify::plan::{
    NotifyAction, NotifyPlan, NotifyRequest, PlanStop, check_options, is_channel_name, plan_notify,
};
pub use notify::send::{SendWords, deliver::send as notify_send, dry_run as notify_dry_run};
pub use parts::{SwitchAction, SwitchRefusal, is_part_name};
pub use pkg::install::InstallRefusal;
pub use pkg::secret::PACKAGE_SECRET;
pub use preset::PresetRefusal;
pub use requester::{FrontEnd, Requester, Trigger};
pub use ssh_key::KeyRefusal;
pub use token::TokenRefusal;
pub use users::{USER_PASSWORD, UserRefusal};

use crate::runner::{JobDesk, Locker, Origin, Started};
use crate::system::Host;
use crate::{Error, Result, Secret};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// An operation that only looks: a typed input in, a typed output back, never a job (OP1).
pub(crate) trait Read {
    /// A flat struct that refuses unknown fields, or [`NoInput`] (OP4).
    type Input: DeserializeOwned + Serialize;
    /// What the read finds.
    type Output: SysLines;
    /// The facts that hold for every call.
    const DECLARATION: Declaration;
    /// The fields of [`Read::Input`], by the same names.
    const FIELDS: &'static [Field];
    /// The resources a call with `input` touches.
    fn targets(input: &Self::Input) -> Vec<Target>;
    /// Reads the system and changes nothing.
    fn read(input: &Self::Input, host: &Host) -> Result<Self::Output>;
}

/// The `hs sys` line form of an output. The lines are a contract (docs/api/sys.toml), written only by the output type.
pub trait SysLines {
    /// The lines, each ended by a newline; empty when there is nothing to say.
    fn sys_lines(&self) -> String;

    /// The bytes of an output that is no text (a picture): a front end writes them as they are, and no lines.
    fn raw_bytes(&self) -> Option<&[u8]> {
        None
    }
}

/// How the plan of a change is made, with its facts as JSON.
type PlanOf = fn(&Requester, &Value, &Host) -> Result<Plan<Value>>;

/// How a change is started as a core job.
type StartOf = fn(
    &Requester,
    &Value,
    Origin<'_>,
    &[(CredentialName, &Secret)],
    &Host,
    &dyn JobDesk,
    &dyn Locker,
) -> Result<Started>;

/// Who starts a job, and the passwords the change needs (JR16).
#[derive(Debug, Clone)]
pub struct Launch<'a> {
    /// The request, its source and who asked.
    pub origin: Origin<'a>,
    /// The passwords, each named as the change declares it.
    pub credentials: &'a [(CredentialName, &'a Secret)],
}

/// How a change declared inline runs, at once and in the process of the caller.
type InlineOf = fn(&Requester, &Value, &Host, &dyn Locker) -> Result<()>;

/// One operation of [`all`], with the types of its input and output out of sight.
#[derive(Debug)]
pub struct Operation {
    declaration: Declaration,
    fields: &'static [Field],
    call: fn(&Requester, &Value, &Host) -> Result<Answer>,
    targets: fn(&Value) -> Result<Vec<Target>>,
    /// The change half of the declaration; None for a read.
    change: Option<ChangeDeclaration>,
    /// The plan and the start of a change; None for a read.
    job: Option<(PlanOf, StartOf)>,
    /// How a change declared inline runs; None for a read and for a change that runs as a job.
    inline: Option<InlineOf>,
    /// The passwords of a change, which the test of OP3 checks; none for a read.
    #[cfg(test)]
    credentials: &'static [CredentialName],
    /// The input read and written again, which the test of the fields compares with them (OP4).
    #[cfg(test)]
    round_trip: fn(&Value) -> Result<Value>,
}

impl Operation {
    /// The facts that hold for every call.
    pub fn declaration(&self) -> &Declaration {
        &self.declaration
    }

    /// The fields of the input.
    pub fn fields(&self) -> &'static [Field] {
        self.fields
    }

    /// The facts that hold for every call of a change (OP3); None for a read.
    pub fn change(&self) -> Option<&ChangeDeclaration> {
        self.change.as_ref()
    }

    /// Checks that `requester` may call the operation (OP6), reads `input` and runs it on `host`.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] when the requester may not call it or `input` is not its input; otherwise what the operation reports.
    pub fn call(&self, requester: &Requester, input: &Value, host: &Host) -> Result<Answer> {
        (self.call)(requester, input, host)
    }

    /// The resources a call with `input` touches (OP5). This touches none of them.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] when `input` is not the input of the operation.
    pub fn targets(&self, input: &Value) -> Result<Vec<Target>> {
        (self.targets)(input)
    }

    /// Checks that `requester` may call the change (OP6), reads `input` and makes its plan on `host`; changes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for a read, when the requester may not call it or `input` is not its input; otherwise what the plan reports.
    pub fn plan(&self, requester: &Requester, input: &Value, host: &Host) -> Result<Plan<Value>> {
        let (plan, _) = self.job()?;
        plan(requester, input, host)
    }

    /// Checks that `requester` may call the change (OP6), reads `input` and starts it as a core job, as
    /// [`start_change`](crate::runner::start_change) does without passwords: a change that declares some is refused there.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for a read, when the requester may not call it or `input` is not its input; otherwise as
    /// [`start_change`](crate::runner::start_change).
    pub fn start(
        &self,
        requester: &Requester,
        input: &Value,
        origin: Origin<'_>,
        host: &Host,
        desk: &dyn JobDesk,
        locker: &dyn Locker,
    ) -> Result<Started> {
        let launch = Launch {
            origin,
            credentials: &[],
        };
        self.start_with(requester, input, launch, host, desk, locker)
    }

    /// As [`Operation::start`], with the passwords the change declares (JR16): they reach the unit of the job and nothing else.
    ///
    /// # Errors
    ///
    /// As [`Operation::start`]; [`Error::Refused`] when `credentials` are not the passwords the change declares.
    pub fn start_with(
        &self,
        requester: &Requester,
        input: &Value,
        launch: Launch<'_>,
        host: &Host,
        desk: &dyn JobDesk,
        locker: &dyn Locker,
    ) -> Result<Started> {
        let (_, start) = self.job()?;
        let Launch {
            origin,
            credentials,
        } = launch;
        start(requester, input, origin, credentials, host, desk, locker)
    }

    /// Whether the change runs inline (ADR 0046 C5) and not as a job: `status done` comes from the call itself.
    pub fn is_inline(&self) -> bool {
        self.inline.is_some()
    }

    /// Checks that `requester` may call the change (OP6), reads `input`, plans it, takes the locks of the files of settings it changes,
    /// plans again and applies when the facts still hold; no job is recorded.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for a read or a change that runs as a job, when the requester may not call it or `input` is not its input; otherwise
    /// as [`run_inline`](crate::runner::run_inline).
    pub fn run_inline(
        &self,
        requester: &Requester,
        input: &Value,
        host: &Host,
        locker: &dyn Locker,
    ) -> Result<()> {
        let name = self.declaration.name;
        let inline = self
            .inline
            .ok_or_else(|| Error::refused(format!("{name} does not run inline")))?;
        inline(requester, input, host, locker)
    }

    fn job(&self) -> Result<(PlanOf, StartOf)> {
        let name = self.declaration.name;
        self.job
            .ok_or_else(|| Error::refused(format!("{name} is a read: it runs no job")))
    }

    fn read<R: Read>() -> Operation {
        Operation {
            declaration: R::DECLARATION,
            fields: R::FIELDS,
            call: dispatch::run_read::<R>,
            targets: |input| Ok(R::targets(&dispatch::read_input::<R>(input)?)),
            change: None,
            job: None,
            inline: None,
            #[cfg(test)]
            credentials: &[],
            #[cfg(test)]
            round_trip: |input| {
                serde_json::to_value(dispatch::read_input::<R>(input)?)
                    .map_err(|error| Error::failed(error.to_string()).because(error))
            },
        }
    }

    fn of_change<C: Change>() -> Operation {
        Operation {
            declaration: C::DECLARATION,
            fields: C::FIELDS,
            call: dispatch::refuse_change::<C>,
            targets: |input| Ok(C::targets(&dispatch::change_input::<C>(input)?)),
            change: Some(C::CHANGE),
            job: Some((dispatch::plan_change::<C>, dispatch::start_job::<C>)),
            inline: dispatch::inline_of::<C>(),
            #[cfg(test)]
            credentials: C::CREDENTIALS,
            #[cfg(test)]
            round_trip: |input| {
                serde_json::to_value(dispatch::change_input::<C>(input)?)
                    .map_err(|error| Error::failed(error.to_string()).because(error))
            },
        }
    }
}

/// Every operation, in one hand-written list (OP2), kept in two halves so that no function grows past the line limit.
pub fn all() -> Vec<Operation> {
    let mut operations = first_half();
    operations.extend(second_half());
    operations.extend(pkg::reads());
    operations.extend(pkg::changes());
    operations.extend(docker::operations());
    operations.extend(instance::operations());
    operations.extend(apps::operations());
    operations.extend(net::operations());
    operations
}

fn first_half() -> Vec<Operation> {
    vec![
        Operation::read::<hardware::HardwareShow>(),
        Operation::read::<health::acks::HealthAcks>(),
        Operation::of_change::<health::HealthAck>(),
        Operation::of_change::<health::HealthUnack>(),
        Operation::of_change::<health::HealthResume>(),
        Operation::of_change::<notify::start::NotifyRemove>(),
        Operation::of_change::<notify::start::NotifyMigrate>(),
        Operation::read::<state::problems::StateProblems>(),
        Operation::read::<overview::OverviewStatus>(),
        Operation::read::<ups::UpsStatus>(),
        Operation::read::<notify::providers::NotifyProviders>(),
        Operation::read::<notify::channels::NotifyChannels>(),
        Operation::read::<notify::channel::NotifyChannel>(),
        Operation::read::<iso::IsoList>(),
        Operation::read::<iso::IsoDir>(),
        Operation::read::<iso::IsoPlan>(),
        Operation::of_change::<iso::IsoRemove>(),
        Operation::read::<expiry::ExpiryList>(),
        Operation::of_change::<expiry::ExpiryAdd>(),
        Operation::of_change::<expiry::ExpiryRemove>(),
        Operation::read::<changes::ChangesList>(),
        Operation::read::<config::ConfigList>(),
        Operation::of_change::<config::ConfigApply>(),
        Operation::of_change::<config::ConfigSet>(),
        Operation::of_change::<config::ConfigSync>(),
    ]
}

fn second_half() -> Vec<Operation> {
    let mut all = vec![
        Operation::read::<dc::DcState>(),
        Operation::read::<preset::PresetList>(),
        Operation::read::<preset::PresetPlan>(),
        Operation::of_change::<preset::PresetApply>(),
        Operation::read::<admin::AdminPlan>(),
        Operation::read::<token::TokenPlan>(),
        Operation::read::<ssh_key::SshKeyList>(),
        Operation::read::<users::UsersList>(),
        Operation::read::<users::UsersGroups>(),
        Operation::read::<users::UsersDetails>(),
        Operation::read::<users::UsersGroupDetails>(),
        Operation::of_change::<users::UsersLock>(),
        Operation::of_change::<users::UsersUnlock>(),
        Operation::of_change::<users::UsersFlush>(),
        Operation::of_change::<users::UsersMembership>(),
        Operation::of_change::<users::UsersUserEdit>(),
        Operation::of_change::<users::UsersGroupEdit>(),
        Operation::of_change::<users::UsersPassword>(),
        Operation::of_change::<users::UsersUserAdd>(),
        Operation::of_change::<users::UsersGroupAdd>(),
        Operation::of_change::<ssh_key::SshKeyAdd>(),
        Operation::of_change::<ssh_key::SshKeyRemove>(),
        Operation::read::<logs::LogsUnits>(),
        Operation::read::<logs::LogsShow>(),
        Operation::read::<parts::PartsList>(),
        Operation::read::<parts::PartsPending>(),
        Operation::of_change::<parts::PartsSwitch>(),
        Operation::read::<rebuild::RebuildPending>(),
        Operation::read::<release::ReleaseShow>(),
        Operation::read::<release::plan::ReleasePlan>(),
        Operation::read::<system_updates::SystemUpdates>(),
        Operation::of_change::<setup::SetupWizardDone>(),
    ];
    all.extend(recipes::operations());
    all
}

/// The operation called `name`.
pub fn find(name: &str) -> Option<Operation> {
    all()
        .into_iter()
        .find(|operation| operation.declaration.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
    use serde_json::json;
    use std::collections::HashSet;

    /// Each operation that the command line or the web interface cannot call, with the reason (ADR 0033 D1).
    const LACKS: &[(&str, &str)] = &[];

    /// An operation that only the checks of a call need: for administrators at the command line.
    struct TestRead;

    struct TestLines;

    impl SysLines for TestLines {
        fn sys_lines(&self) -> String {
            "ran\n".to_string()
        }
    }

    impl Read for TestRead {
        type Input = NoInput;
        type Output = TestLines;
        const DECLARATION: Declaration = Declaration {
            name: "test read",
            summary: "A read for tests",
            role: Role::Admin,
            callers: &[Caller::Cli],
        };
        const FIELDS: &'static [Field] = &[];

        fn targets(_input: &NoInput) -> Vec<Target> {
            vec![Target {
                resource: Resource::Instances,
                access: Access::Reads,
            }]
        }

        fn read(_input: &NoInput, _host: &Host) -> Result<TestLines> {
            Ok(TestLines)
        }
    }

    fn call(requester: &Requester, input: &Value) -> Result<Answer> {
        let host = Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(FakeScripts::default()),
        );
        Operation::read::<TestRead>().call(requester, input, &host)
    }

    fn person(role: Role, front_end: FrontEnd) -> Requester {
        Requester::person("anna", role, front_end)
    }

    /// An input with a value of the right kind in every field.
    fn example(fields: &[Field]) -> Value {
        let values = fields.iter().map(|field| {
            let value = match field.kind {
                FieldKind::Text => json!("x"),
                FieldKind::Integer => json!(1),
                FieldKind::Boolean => json!(true),
                FieldKind::TextList => json!(["x"]),
            };
            (field.name.to_string(), value)
        });
        Value::Object(values.collect())
    }

    fn sorted_keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn fields_match_the_input_type() {
        for operation in all() {
            let name = operation.declaration().name;
            let given = example(operation.fields());
            let written = (operation.round_trip)(&given).expect(name);
            assert_eq!(sorted_keys(&written), sorted_keys(&given), "{name}");
        }
    }

    #[test]
    fn a_read_declares_no_changes() {
        let reads = all()
            .into_iter()
            .filter(|operation| operation.change().is_none());
        for operation in reads {
            let name = operation.declaration().name;
            let input = example(operation.fields());
            let targets = operation.targets(&input).expect(name);
            let only_reads = targets.iter().all(|target| target.access == Access::Reads);
            assert!(only_reads, "{name}");
        }
    }

    #[test]
    fn every_change_follows_op3() {
        for operation in all() {
            if let Some(change) = operation.change() {
                let problems =
                    change::tests::problems(operation.declaration(), change, operation.credentials);
                assert_eq!(problems, Vec::<String>::new());
            }
        }
    }

    #[test]
    fn the_targets_need_the_input_of_the_operation() {
        let operation = Operation::read::<TestRead>();
        let targets = operation.targets(&json!({})).expect("targets");
        let all_instances = Target {
            resource: Resource::Instances,
            access: Access::Reads,
        };
        assert_eq!(targets, [all_instances]);
        let refused = operation.targets(&json!({"name": "x"}));
        assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
    }

    #[test]
    fn all_instances_are_written_as_instance_star() {
        assert_eq!(Resource::Instances.to_string(), "instance:*");
    }

    fn refusal(outcome: Result<Answer>) -> String {
        match outcome {
            Err(error @ Error::Refused(_)) => error.message().to_string(),
            other => panic!("not refused: {other:?}"),
        }
    }

    fn is_lower_case_words(name: &str) -> bool {
        name.split(' ').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|letter| letter.is_ascii_lowercase() || letter == '-')
        })
    }

    /// Each operation that also answers a `hs sys` row, with the words of that row in scripts/lib/sys-roles.tsv.
    const SYS_ROWS: &[(&str, &str)] = &[
        ("changes list", "changes list"),
        ("apps health", "apps health"),
        ("apps list", "apps list"),
        ("config list", "config list"),
        ("config apply", "config plan <action>"),
        ("config set", "config plan <action>"),
        ("config sync", "config plan <action>"),
        ("instance list", "ct list"),
        ("instance pools", "ct pools"),
        ("instance profiles", "ct profiles"),
        ("instance snapshots", "ct snapshots <ct>"),
        ("instance start", "ct start <ct> <action>"),
        ("instance stop", "ct start <ct> <action>"),
        ("logs units", "logs units"),
        ("logs show", "logs show"),
        ("parts list", "parts list"),
        ("parts pending", "parts pending"),
        ("parts switch", "parts plan <action>"),
        ("rebuild pending", "rebuild pending"),
        ("recipes list", "recipes list"),
        ("recipes versions", "recipes versions"),
        ("recipes steps", "recipes steps <recipe>"),
        ("recipes asks", "recipes asks <recipe>"),
        ("release show", "release show"),
        ("release plan", "release plan <action>"),
        ("setup wizard-done", "setup plan <action>"),
        ("system updates", "system updates"),
    ];

    #[test]
    fn a_sys_row_asks_for_the_role_its_operation_declares() {
        // OP13: the role table is generated from docs/api/sys.toml, which the web server follows
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/lib/sys-roles.tsv"
        );
        let table = std::fs::read_to_string(path).expect("sys-roles.tsv");
        for (name, row) in SYS_ROWS {
            let role = table
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .find(|(words, _)| words == row)
                .and_then(|(_, rest)| rest.split('\t').next())
                .expect(row);
            let operation = find(name).expect(name);
            assert_eq!(operation.declaration().role.word(), role, "{name}");
        }
    }

    #[test]
    fn find_gives_the_operation_of_that_name_only() {
        let operation = find("instance list").expect("the operation");
        assert_eq!(operation.declaration().name, "instance list");
        assert!(find("instance").is_none());
    }

    #[test]
    fn names_are_unique() {
        let mut seen = HashSet::new();
        for operation in all() {
            let name = operation.declaration().name;
            assert!(seen.insert(name), "{name} is there twice");
        }
    }

    #[test]
    fn names_are_lower_case_words() {
        assert!(is_lower_case_words("instance list"));
        for wrong in ["", "Instance list", "instance  list", "instance_list"] {
            assert!(!is_lower_case_words(wrong), "{wrong:?}");
        }
        for operation in all() {
            let name = operation.declaration().name;
            assert!(is_lower_case_words(name), "{name}");
        }
    }

    #[test]
    fn operations_a_front_end_lacks_are_named_with_a_reason() {
        let lacking: Vec<&str> = all()
            .iter()
            .map(Operation::declaration)
            .filter(|declaration| {
                [Caller::Cli, Caller::Web]
                    .iter()
                    .any(|caller| !declaration.callers.contains(caller))
            })
            .map(|declaration| declaration.name)
            .collect();
        let named: Vec<&str> = LACKS.iter().map(|(name, _)| *name).collect();
        assert_eq!(lacking, named);
        assert!(LACKS.iter().all(|(_, reason)| !reason.is_empty()));
    }

    #[test]
    fn a_viewer_cannot_call_an_admin_operation() {
        let viewer = person(Role::Viewer, FrontEnd::Cli);
        assert_eq!(
            refusal(call(&viewer, &json!({}))),
            "test read needs the role admin; anna has the role viewer"
        );
    }

    #[test]
    fn the_web_cannot_call_a_cli_only_operation() {
        let admin = person(Role::Admin, FrontEnd::Web);
        assert_eq!(
            refusal(call(&admin, &json!({}))),
            "test read cannot be called from the web interface"
        );
    }

    #[test]
    fn a_timer_cannot_call_an_operation_without_timer() {
        for trigger in [Trigger::Timer, Trigger::Hook, Trigger::Boot] {
            let system = Requester::system(trigger, "nightly.service");
            let reason = refusal(call(&system, &json!({})));
            assert!(
                reason.starts_with("test read needs a person; the "),
                "{reason}"
            );
        }
    }

    #[test]
    fn an_admin_from_the_cli_may_call_it() {
        let admin = person(Role::Admin, FrontEnd::Cli);
        for input in [json!({}), Value::Null] {
            let answer = call(&admin, &input).expect("an answer");
            assert_eq!(answer.sys_lines(), "ran\n");
        }
    }

    #[test]
    fn an_unknown_input_key_is_refused() {
        let admin = person(Role::Admin, FrontEnd::Cli);
        let reason = refusal(call(&admin, &json!({"name": "x"})));
        assert!(reason.starts_with("unknown field `name`"), "{reason}");
    }

    #[test]
    fn a_change_called_directly_is_refused_as_a_job() {
        let admin = person(Role::Admin, FrontEnd::Cli);
        let host = Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(FakeScripts::default()),
        );
        for name in ["instance start", "instance stop"] {
            let operation = find(name).expect(name);
            let outcome = operation.call(&admin, &json!({"instance": "web"}), &host);
            assert_eq!(
                refusal(outcome),
                format!("{name} is a change: it runs as a job")
            );
        }
    }

    #[test]
    fn a_change_is_planned_through_its_operation() {
        let (host, changes) = instance::tests::host(None);
        let admin = person(Role::Admin, FrontEnd::Web);
        let operation = find("instance stop").expect("instance stop");
        let plan = operation
            .plan(&admin, &json!({"instance": "web", "keep_off": true}), &host)
            .expect("a plan");
        assert_eq!(plan.steps, ["stop the instance", "keep it off at boot"]);
        assert_eq!(plan.facts, json!({"exists": true, "kind": "container"}));
        assert_eq!(changes.calls(), Vec::<String>::new());
        let viewer = person(Role::Viewer, FrontEnd::Web);
        let refused = operation.plan(&viewer, &json!({"instance": "web"}), &host);
        assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
        let unknown = operation.plan(&admin, &json!({"name": "web"}), &host);
        assert!(matches!(unknown, Err(Error::Refused(_))), "{unknown:?}");
    }

    #[test]
    fn a_read_has_no_plan() {
        let (host, _) = instance::tests::host(None);
        let admin = person(Role::Admin, FrontEnd::Cli);
        let operation = find("instance list").expect("instance list");
        match operation.plan(&admin, &json!({}), &host) {
            Err(error @ Error::Refused(_)) => {
                assert_eq!(error.message(), "instance list is a read: it runs no job");
            }
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn no_input_is_written_as_an_empty_object() {
        assert_eq!(serde_json::to_value(NoInput).expect("a value"), json!({}));
    }
}
