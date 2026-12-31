//! What [`super::Incus::instances`] tells about one instance.

/// What kind of machine an instance is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceType {
    /// The type `virtual-machine`.
    VirtualMachine,
    /// Every other type.
    Container,
}

/// One instance, as `incus list` reports it. A text is None when Incus gives no value (a missing key, `null` or `false`); an empty
/// text stays an empty text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The name.
    pub name: String,
    /// Virtual machine or container.
    pub instance_type: InstanceType,
    /// Such as `Running` or `Stopped`.
    pub status: Option<String>,
    /// The first IPv4 address of `eth0`, or of `enp5s0` when there is no `eth0`.
    pub ipv4: Option<String>,
    /// `limits.memory`.
    pub memory_limit: Option<String>,
    /// `limits.cpu`.
    pub cpu_limit: Option<String>,
    /// True when `boot.autostart` is `true`.
    pub is_autostart: bool,
    /// True when the device `eth0` has a MAC address of its own.
    pub has_pinned_mac: bool,
    /// `security.nesting`.
    pub nesting: Option<String>,
    /// The size of the device `root`.
    pub root_size: Option<String>,
    /// How many snapshots there are.
    pub snapshot_count: usize,
    /// When the last snapshot of the list was made.
    pub last_snapshot_created_at: Option<String>,
    /// Memory in use, in bytes.
    pub memory_usage: i64,
    /// CPU time used, in nanoseconds.
    pub cpu_usage: i64,
    /// How many disk devices are mounted somewhere else than `/`.
    pub bindings: usize,
    /// When the instance last started.
    pub last_used_at: Option<String>,
    /// `user.hs.managed_by`: what manages this instance.
    pub managed_by: Option<String>,
}
