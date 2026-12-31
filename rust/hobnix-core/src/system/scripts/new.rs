//! [`BashScripts`] as this installation is set up: the programs, the folders and what each script gets of the environment.

use super::super::config::Config;
use super::environment::{self, Caller, Environment};
use super::{BashScripts, START_JOB_TIME_LIMIT, sys_read};

impl BashScripts {
    pub(crate) fn new(config: &Config) -> BashScripts {
        let environment = |lists, caller| Environment::of(config, lists, caller);
        BashScripts {
            bash: config.program("bash"),
            python: config.program(config.filled("HS_PYTHON").unwrap_or("python3")),
            search_path: config.search_path().to_os_string(),
            folder: config.scripts_folder().map(str::to_string),
            vault: config.vault_script(),
            remote: config.remote_script(),
            vault_environment: environment(environment::VAULT_USAGE, Caller::OrUi),
            job_environment: environment(environment::START_JOB, Caller::OrUi),
            remote_environment: environment(environment::REMOTE_SCRIPT, Caller::AsGiven),
            event_environment: environment(environment::EMIT_EVENT, Caller::AsGiven),
            live_environment: environment(environment::REFRESH_LIVE, Caller::AsGiven),
            bump_environment: environment(environment::BUMP_JOB_RECORDS, Caller::AsGiven),
            extension_environment: environment(environment::EXTENSION_LIST, Caller::AsGiven),
            instance_environment: environment(environment::MANAGE_CT_USERS, Caller::AsGiven),
            notify_environment: environment(environment::NOTIFY_SCRIPT, Caller::AsGiven),
            registry_environment: environment(environment::REGISTRY_SCRIPT, Caller::AsGiven),
            spool_environment: environment(environment::EVENT_SPOOLS, Caller::AsGiven),
            overview_environment: environment(environment::OVERVIEW_STATUS, Caller::AsGiven),
            program_environment: environment(environment::PACKAGE_PROGRAM, Caller::AsGiven),
            package_environment: environment(environment::PACKAGE_STAGE, Caller::AsGiven),
            incident_environment: environment(environment::STORAGE_INCIDENT_ALERT, Caller::AsGiven),
            incident_script: config.filled("HS_STORAGE_INCIDENT").map(str::to_string),
            sys: sys_read::SysRead::of(config),
            start_job_time_limit: START_JOB_TIME_LIMIT,
        }
    }
}
