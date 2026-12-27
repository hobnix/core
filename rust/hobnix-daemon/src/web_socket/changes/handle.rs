//! `_change` and `_change_run` of scripts/web-serve.py, in their order: the credential and its CSRF token, the shape of the change, the
//! request id, the pool, the role, the claim of the request id, then the run.

use super::body::{Accepted, share_name_refusal, validate};
use super::parse::parse_change;
use super::requests::{Asked, Claim, Requests, Running};
use crate::journal::Journal;
use crate::web_socket::auth::{Principal, Signin};
use crate::web_socket::reads::ReadStore;
use hobnix_core::Secret;
use hobnix_core::api::allow::{Changes, Pattern};
use hobnix_core::api::socket::{ChangeOutcome, PlanRequest, StartRequest};
use hobnix_core::api::{IdempotencyKey, REQUEST_ID_REUSED};
use hobnix_core::auth::{actor_name, sha256_hex};
use hobnix_core::jobs::RequestId;
use hobnix_core::log::Level;
use hobnix_core::system::{Host, SysChange};
use serde_json::{Value, json};
use std::path::PathBuf;

/// web-serve.py `POOL_NAME`.
const POOL_NAME: &str = "^[a-z][a-z0-9]{0,11}$";

const NOT_ALLOWED: &str = "That change is not allowed.";

/// The allowlist and the request ids of the plans and starts.
#[derive(Debug)]
pub struct ChangeStore {
    pub(super) host: Host,
    reads: ReadStore,
    changes: Changes,
    pool_name: Pattern,
    /// lib/live-areas.tsv: which topics a started change of an area reads again.
    areas: PathBuf,
    pub(super) requests: Requests,
    journal: Journal,
}

/// A run: its exit code and output.
struct Ran {
    code: i32,
    out: String,
}

fn answer(code: u16, body: Value) -> ChangeOutcome {
    ChangeOutcome::Answer { code, body }
}

fn not_allowed() -> ChangeOutcome {
    answer(400, json!({"error": NOT_ALLOWED}))
}

/// The name as `--by` gets it: the characters of the audit log.
fn by(user: &str) -> String {
    let kept = |character: char| character.is_ascii_alphanumeric() || "._@-".contains(character);
    user.chars()
        .map(|character| if kept(character) { character } else { '_' })
        .collect()
}

/// The words after `hs sys` of a change.
pub(super) fn command(principal: &Principal, verb: &str, change: &PlanRequest) -> Vec<String> {
    let area = change.area.as_str();
    let mut words: Vec<String> = area.split('/').map(str::to_owned).collect();
    words.push(verb.to_owned());
    words.extend(change.args.iter().cloned());
    let start = verb == "start";
    if let Some(confirm) = change
        .confirm
        .as_ref()
        .filter(|text| start && !text.is_empty())
    {
        words.extend(["--confirm".to_owned(), confirm.clone()]);
    }
    let role = principal.role.word().to_owned();
    // ADR 0018 rule 11: who answers or started the run, and with which role (ADR 0012)
    let answers = area == "jobs" && change.args.first().is_some_and(|arg| arg == "answer");
    let interactive = area == "recipes" && change.args.iter().any(|arg| arg == "--interactive");
    if answers || interactive || (area == "apps" && start) {
        words.extend([
            "--by".to_owned(),
            by(&principal.user),
            "--role".to_owned(),
            role.clone(),
        ]);
    }
    if area == "ops" {
        // the core checks it against the operation (ADR 0045 O6); never from the client
        words.extend(["--role".to_owned(), role.clone()]);
    }
    if area == "token" {
        // the owner of a new token and the most it may have; never from the client
        let owner = actor_name(&principal.user);
        words.extend(["--by".to_owned(), owner, "--cap".to_owned(), role]);
    }
    if area == "fm" && start {
        words.extend(["--by".to_owned(), by(&principal.user)]);
    }
    words
}

impl ChangeStore {
    /// A store over the changes of the core; a start forgets the kept answers of `reads`. None when the list of the core cannot be
    /// read (a test reads all of it).
    pub fn new(
        host: Host,
        reads: ReadStore,
        areas: PathBuf,
        journal: Journal,
    ) -> Option<ChangeStore> {
        Some(ChangeStore {
            host,
            reads,
            changes: Changes::core().ok()?,
            pool_name: Pattern::new(POOL_NAME).ok()?,
            areas,
            requests: Requests::default(),
            journal,
        })
    }

    /// [`ChangeStore::new`] with the table of the scripts this installation has (`HS_SCRIPTS`).
    pub fn from_env(host: Host, reads: ReadStore, journal: Journal) -> Option<ChangeStore> {
        let areas = std::env::var_os("HS_SCRIPTS")
            .map_or_else(PathBuf::new, PathBuf::from)
            .join("lib/live-areas.tsv");
        ChangeStore::new(host, reads, areas, journal)
    }

    /// The answer to a plan: it reads only and has no request id.
    pub fn plan(&self, signin: &Signin, request: &PlanRequest) -> ChangeOutcome {
        self.change(signin, "plan", request, None)
    }

    /// The answer to a start.
    pub fn start(&self, signin: &Signin, request: StartRequest) -> ChangeOutcome {
        let (change, request_id) = request.split();
        self.change(signin, "start", &change, request_id.as_deref())
    }

    fn change(
        &self,
        signin: &Signin,
        verb: &str,
        change: &PlanRequest,
        request_id: Option<&str>,
    ) -> ChangeOutcome {
        let principal = match signin.authenticate(&change.credential, &change.client, true) {
            Ok(principal) => principal,
            Err(refusal) => return ChangeOutcome::Refused { refusal },
        };
        let Some(Accepted { input }) = validate(&self.changes, change) else {
            return match share_name_refusal(&change.area, &change.args) {
                Some(why) => answer(400, json!({"error": why, "code": "share.name-too-long"})),
                None => not_allowed(),
            };
        };
        let key = match request_id.map(IdempotencyKey::parse).transpose() {
            Ok(key) => key.map(IdempotencyKey::into_request_id),
            Err(_) => return not_allowed(),
        };
        let actor = principal.actor();
        if change.area == "pool" && !self.pool_change_ok(&change.args, &actor) {
            return not_allowed();
        }
        let words = command(&principal, verb, change);
        // the role is asked for the words without what this daemon adds after the arguments
        let mut asked_words: Vec<&str> = change.area.split('/').collect();
        asked_words.push(verb);
        asked_words.extend(change.args.iter().map(String::as_str));
        if let Err(refusal) = signin.allowed(&principal, &asked_words, true, &[]) {
            return ChangeOutcome::Refused { refusal };
        }
        let id =
            key.map(|key| RequestId::for_actor(&principal.user, principal.token.as_deref(), &key));
        let asked = Asked {
            area: change.area.clone(),
            args: change.args.clone(),
            confirm: change.confirm.clone(),
            input: input
                .as_ref()
                .map_or_else(String::new, |text| sha256_hex(text.expose())),
        };
        let running = match id.as_ref().map(|id| self.requests.claim(id, &asked)) {
            None => None,
            Some(Claim::Run(running)) => Some(running),
            Some(Claim::Repeat(body)) => {
                self.log("web_change_repeated", &principal, change);
                return answer(200, body);
            }
            Some(Claim::Reused) => {
                let error = "This request id was used for another change.";
                return answer(409, json!({"error": error, "code": REQUEST_ID_REUSED}));
            }
            // the first send still runs: the same answer as a timeout
            Some(Claim::Busy) => return answer(200, parse_change("", 124)),
        };
        if verb == "start" {
            self.log("web_change", &principal, change);
        }
        let ran = self.run(&words, &actor, id.as_ref(), input.as_ref());
        let body = parse_change(&ran.out, ran.code);
        if let Some(running) = &running {
            keep(running, &ran, asked, &body);
        }
        if verb == "start" {
            self.after_start(&change.area);
        }
        answer(200, body)
    }

    fn run(
        &self,
        words: &[String],
        actor: &str,
        request: Option<&RequestId>,
        stdin: Option<&Secret>,
    ) -> Ran {
        let (code, out) = self.host.scripts().sys_change(&SysChange {
            argv: words,
            actor,
            request,
            stdin,
        });
        Ran { code, out }
    }

    /// The area, the person and the arguments; never the input.
    fn log(&self, event: &str, principal: &Principal, change: &PlanRequest) {
        let args = change.args.join(" ");
        self.journal.write(
            Level::Info,
            event,
            &[
                ("user", &principal.user),
                ("area", &change.area),
                ("args", &args),
            ],
        );
    }

    /// A change of the area pool names a pool that exists (add, adopt, import: also a new one); close, open and convert only a
    /// `SnapRAID` pool. A failing `pool list` means the two fixed pools of unknown kind.
    fn pool_change_ok(&self, args: &[String], actor: &str) -> bool {
        let (Some(name), Some(action)) = (args.first(), args.get(1)) else {
            return false;
        };
        if !self.pool_name.is_match(name) {
            return false;
        }
        if matches!(action.as_str(), "add" | "adopt" | "import") {
            return true;
        }
        let list = ["pool".to_owned(), "list".to_owned()];
        let (code, out) = self.host.scripts().sys_read(&list, actor);
        let kind = if code == 0 {
            out.lines().find_map(|line| {
                let mut cells = line.split('\t');
                let (pool, role, kind) = (cells.next()?, cells.next()?, cells.next()?);
                let row = cells.next().is_some()
                    && pool == name
                    && matches!(role, "data" | "apps")
                    && matches!(kind, "zfs" | "snapraid");
                row.then(|| kind.to_owned())
            })
        } else {
            match name.as_str() {
                "bulk" => Some("-".to_owned()),
                "fast" => Some("zfs".to_owned()),
                _ => None,
            }
        };
        let Some(kind) = kind else {
            return false;
        };
        !matches!(action.as_str(), "close" | "open" | "convert")
            || kind == "snapraid"
            || kind == "-"
    }

    /// What the pages show next is read again, and the live collector reads the topics of the area (web-serve.py `area_refresh`).
    fn after_start(&self, area: &str) {
        self.reads.clear();
        let group = match area.strip_prefix("ext/") {
            Some(package) => Some(format!("ext-{package}")),
            None => std::fs::read_to_string(&self.areas).ok().and_then(|table| {
                table
                    .lines()
                    .filter(|line| !line.starts_with('#'))
                    .filter_map(|line| line.split_once('\t'))
                    .find(|(name, _)| *name == area)
                    .and_then(|(_, rest)| rest.split('\t').next())
                    .map(str::to_owned)
            }),
        };
        let scripts = self.host.scripts();
        let refreshed = match group {
            Some(group) => scripts.refresh_topics(&[format!("@{group}")]),
            // no resource named: every topic
            None => scripts.refresh_live(&[]),
        };
        if let Err(error) = refreshed {
            let error = error.to_string();
            self.journal
                .write(Level::Warn, "web_refresh_failed", &[("error", &error)]);
        }
    }
}

/// The command ran (it printed its own status line): a resend gets this answer. A run that timed out or did not start runs again.
fn keep(running: &Running<'_>, ran: &Ran, asked: Asked, body: &Value) {
    let own_status = ran.out.lines().any(|line| line.starts_with("status\t"));
    if own_status && !matches!(ran.code, 124 | 127) {
        running.keep(asked, body.clone());
    }
}
