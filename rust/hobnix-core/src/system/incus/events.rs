//! The event streams of Incus: the arguments of `incus monitor` and of `docker events` inside the instance `docker`.

/// The lifecycle events of Incus as JSON lines.
pub(super) const LIFECYCLE_ARGUMENTS: [&str; 3] = ["monitor", "--type=lifecycle", "--format=json"];

/// The real lifecycle actions of a Docker container, network and volume: no `exec_*` and no `health_status`, which come once for each run of
/// a health check and each container.
const DOCKER_ACTIONS: [&str; 16] = [
    "create",
    "start",
    "stop",
    "die",
    "destroy",
    "kill",
    "pause",
    "unpause",
    "rename",
    "update",
    "remove",
    "oom",
    "connect",
    "disconnect",
    "mount",
    "unmount",
];

/// The arguments of `docker events` inside the instance `docker`.
pub(super) fn docker_arguments() -> Vec<String> {
    let mut args: Vec<String> = [
        "exec",
        "docker",
        "--",
        "docker",
        "events",
        "--format",
        "{{json .}}",
    ]
    .map(str::to_string)
    .to_vec();
    for kind in ["container", "network", "volume"] {
        args.extend(["--filter".to_string(), format!("type={kind}")]);
    }
    for action in DOCKER_ACTIONS {
        args.extend(["--filter".to_string(), format!("event={action}")]);
    }
    args
}
