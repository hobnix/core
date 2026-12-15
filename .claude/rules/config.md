---
paths:
  - "machine.toml*"
  - "config/**"
  - "configuration.nix"
  - "install.nix"
  - "installer/**"
  - "presets/**"
  - "capabilities/**/capability.toml"
  - "capabilities/**/module.nix"
  - "capabilities/options.nix"
  - "capabilities/default.nix"
  - "scripts/lib/machine.sh"
  - "scripts/lib/setting.sh"
  - "scripts/lib/capability.sh"
  - "scripts/machine-*"
  - "scripts/schema-gen.py"
  - "scripts/preset*"
  - "scripts/install-wizard.sh"
  - "scripts/rebuild.sh"
  - "scripts/update.sh"
  - "tests/schema.sh"
  - "tests/machine-toml.sh"
  - "tests/preset.sh"
  - "tests/capabilities.sh"
  - "tests/install-wizard.sh"
---

# machine.toml, schema, capabilities, roles, presets, installer

Loaded when you touch the files above (path-scoped rule). The root CLAUDE.md has the rules that always apply.
Capabilities and extension packages: `.claude/rules/capabilities.md` (loads when you touch `capabilities/**`, `scripts/ext.sh`, `scripts/lib/capability.sh`).

- machine.toml (TOML, replaced machine.nix on 2026-10-10, not yet run on the server) also holds `hostName` (Linux + Windows network name, resolved via mDNS)
  and `adDomain` (Samba joins that AD as a member; share logins are domain users; an inline table `{ realm = "...", workgroup = "..." }`).
  configuration.nix and install.nix read it with `builtins.fromTOML (builtins.readFile ./machine.toml)` and fall back to `import ./machine.nix` while
  only the old file exists (remove with scripts/machine-merge.sh one release later). Keys stay flat (the two sets `vlans` and `adDomain` are inline
  tables on ONE line: a `[table]` header would swallow every later key); every default is written ONCE, in `config/schema.toml` (`default`); `config/defaults.nix` is generated from it and the Nix files read `machine = defaults // <machine.toml>`, so a new option needs no `or` (only a default that refers to another setting, like siteName, stays an `or`). TOML has no
  null: "off" = the option is commented out. NEVER grep/sed the file in a script: `scripts/lib/machine.sh` (`machine_get`, `machine_get_json`,
  `machine_has`, `machine_set`, `machine_unset`; knob HS_MACHINE_FILE, default /etc/nixos/machine.toml) calls `scripts/machine-toml.py` (stdlib
  tomllib; get/set/unset edit ONE line and keep the comments, a result that does not parse is not written). `machine.toml.example` is the layout:
  sections (Server, Interface, Network, Storage, Backup, Accounts, Messages, History and status, Hardware), one option per paragraph; a paragraph's
  option is its LAST `name = ...` / `# name = ...` line (exactly one space after the #; prose lines, also in the indented examples, must not look
  like that) and runs to the end of the paragraph; `# name = value` is an optional option that is off. `hs config sync` (scripts/machine-sync.sh,
  tests/machine-toml.sh) rewrites machine.toml in the example's layout with the user's values, so `diff machine.toml machine.toml.example` shows only
  the values: new options appear in their place, commented out; keys the example does not know go into a closing section; the user's own comments in
  the paragraphs are replaced by the example's; copy in /var/lib/hs/machine.toml.before-sync; `--check`/`--list` only report. `hs config check`
  (typos, types from the example's values, missing required = the active options of the example, `CHANGEME`) runs at the start of rebuild.sh.
  `hs config migrate` converts an old machine.nix (`nix-instantiate --eval --strict --json`) and keeps it as machine.nix.migrated; `hs update` does
  it once and then `sync`s. After the sync `hs update` asks (choose: rebuild now / stop here) when options are new and a person is at a terminal
  (`--yes` never asks, `--stop-on-new` always stops, no terminal or HS_CALLER rebuilds; stopping sends an info push and exits 0, `hs rebuild` follows).
  `scripts/machine-merge.sh` is only a shim for the OLD update.sh that runs once from the new checkout. New options need a paragraph like that in the example.
  **The example is generated** from `config/schema.toml` (docs/PLAN-modular-core.md step 1): add or change an option THERE, then run `python3 scripts/schema-gen.py write`
  (it also rewrites `scripts/lib/config-keys.sh`, `config/defaults.nix`, `config/items.gen.json` (the options as `hs sys config list` shows them; the core reads it), `scripts/lib/capabilities.tsv` and the `CONFIG_KEYS` allowlist in web-serve.py; `tests/schema.sh` fails when any of them is stale or when the Nix files read a key the schema lacks). Never edit those generated files by hand.
  **Runtime settings** (step 2): options with `store = "settings"` in the schema (language, loginMessage, icons, backupNewShares, notifyUrl, heartbeatUrl, webAccent, proxyStatusUrl, vpsHost, webTerminal*) are NOT in machine.toml/the example any more: one file each in /var/lib/hs/settings (the push addresses keep /var/lib/hs/notify-url and heartbeat-url), written by `hs config set` / `hs sys config start set` with no rebuild, read with `setting_get` (scripts/lib/setting.sh; hs-web via `runtime_setting`, the Rust side via `i18n::runtime_setting`), falling back to the /etc/hs file Nix still writes from an old machine.toml line. `hs config migrate-settings` (run by `hs update` before the sync) moves old lines over. A new script that needs such a value calls `setting_get`, never `cat /etc/hs/...`.

- **Roles and the edge node** (guide docs/operations.md, "Run a public edge node"). The `proxyserver` repo is deprecated (2026-10-27): its job is the role `edge` of THIS repo. `role` in machine.toml
  (`homeserver` default | `edge` | `minimal`); `homeserver` implies the capabilities `storage`, `incus`, `samba`, `backup` (their code is capabilities/<name>/module.nix, moved out of configuration.nix;
  keep lists that several parts add to in configuration.nix, gated with `hasStorage`/`hasIncus`/`hasSamba`, because a moved list item can change the store path; prove a refactor of the Nix side by comparing
  `nix-instantiate` store paths before and after). Edge capabilities `edge-mail`, `edge-ports`, `edge-watcher`, `edge-status` (options `edge*`, preset `edge`, `hs-install --role edge`); the facts and the
  status document come from scripts/lib/edge_facts.py (standard library only; test tests/edge-facts.sh), the health check is scripts/edge-health.sh, the watcher is vps/hs-watch.sh (the ONE copy; scripts/lib/ntfy.sh and
  scripts/deck-serve.py are shared too: no "change both" any more for an edge node). Hard rules: never forward 22, 25, 80, 2222 or 41641 (assertion in edge-ports); an edge node's `sshOverIp` is closed only after Tailscale SSH works;
  the status key line is `nodeKeys` (forced command `scripts/node-remote.sh`, `status` only, ssh user root, port 2222, node kind `edge`); the DNS/MX cutover is a checklist and is never done by a command.

- Presets: `presets/<name>.toml` (`[machine]` keys for machine.toml, `[settings]` for the runtime settings, `recipes` to read); `hs preset list|show|apply` (scripts/preset.sh over preset.py) fills only what is NOT set yet, shows a plan and asks first, never overwrites; the public tree has `minimal`, `edge` and `example-server` (a fully equipped server with made-up values); the author's own preset lives in a private repository; tests/preset.sh.

- Installer ISO (step 10a): `installer/iso.nix` (minimal NixOS installer + a copy of the repo in /etc/hs-installer + the command `hs-install` = scripts/install-wizard.sh); build with `scripts/dev/build-iso.sh` (`--eval` only evaluates; CI evaluates on every push and builds on a `v*` tag, attaching the ISO to the release). The wizard erases ONE disk (typed name, or `--confirm-disk`), refuses to run unless /iso is mounted (never on an installed server), writes machine.toml with machine-toml.py, applies a preset, records the setup choice (`--blueprint|--parts|--core-only`, lib/setup-choice.sh, file `/var/lib/hs/setup-choice`, read by `hs first-run`; the installer fetches nothing) and runs nixos-install with install.nix; tests/install-wizard.sh uses HS_INSTALL_SKIP_DISK=1. Not run on real hardware or in a VM yet.

- Time zone: `timeZone = "Europe/Vienna"` in machine.toml (`hs config set timeZone ...`, default none = UTC, which put the Matrix cards 2 h off) sets `time.timeZone`; recipes read the zone from `timedatectl` when they run, so matrix-hook and arr must be run again after a change.

- Login shell is zsh for all users (autosuggestions, syntax highlighting, fzf), prompt is
  starship with plain-text symbols (no Nerd Font needed) in Catppuccin Mocha. Scripts stay
  bash. `environment.enableAllTerminfo` covers Ghostty/Kitty/WezTerm over SSH.

- `gpu` in machine.toml (`"nvidia"`, `"amd"`, `"intel"` or a list; no line = no graphics driver)
  decides what configuration.nix installs: nvidia = videoDrivers + hardware.nvidia (open
  modules) + container toolkit; amd/intel = only the kernel driver (containers bring their own
  Mesa/VAAPI). A server without a card (test server, VM) leaves it out, otherwise the CDI
  generator fails at every switch ("Driver Not Loaded") and `hs update` ends red. hs rebuild
  warns when an NVIDIA card is built in (/sys/class/drm vendor 0x10de) and machine.toml has
  no gpu line, because the default changed from "always nvidia" to "none".

- `incusUi` in machine.toml (default true) -> /etc/hs/incus-ui (on|off). Off: no Incus web UI, port 8443
  closed, no `core.https_address` in the preseed (an address set earlier stays until you unset it by hand:
  `incus config unset core.https_address`), no Incus tile on the dashboard.

- New servers are installed with install.nix (minimal, no pools needed), then switched to
  configuration.nix once the pools exist. No config editing in between.
- `page` in config/schema.toml (section or option) picks the Settings subpage of a key (`general network storage backups access updates capabilities advanced` or `cap:<name>`); an option with `capability` goes to that capability's page; `advanced` alone is only for options that are not settable. A capability manifest may have `[settings]` with `icon`, `entry` (a tree page even without options) and `status` (the words of a `sys` row, e.g. `gateway health`: the page polls it and shows a status panel, web/src/settings/StatusPanel.svelte). `apply` (area and verb of the change, e.g. `gateway setup`) with `[[settings.steps]]` (`id`, `title`, `text`, `keys`, optional `question`, and `[[settings.steps.options]]` `id`, `label`, `text`, `set`, `recommended` = a wizard, one question per screen: web/src/ui/Wizard.svelte) declares a guided setup: schema-gen dies on a duplicate id, a key that is no schema option, an option key outside the step's `keys`, a non-string value, options without a question, presets (replaced by options), an option without text, a non-bool or a second `recommended`, an option value that is not one of the key's `choices`, or `apply` without steps; the page (web/src/settings/WizardSteps.svelte, pure logic steps.js; a step's keys that no option sets are fields under the choices) edits one draft, the Advanced toggle shows the same keys, Review opens the plan `<area> plan <verb> --set k=v...`. All of it feeds web/src/settings/layout.gen.json (generated).
  A step may have `when = { key = "value" }` (table; keys are schema options, values strings that are one of the key's `choices`; also allowed on capability steps). Core pages declare the same steps at the END of config/schema.toml: `[[page]]` (`id` one of general network storage backups access, once; only `id` and `steps`, no `apply`) with `[[page.steps]]` in the `[[settings.steps]]` format; every step key must be settable and on that page. They land in layout.gen.json as `core` (`apply` is always `config apply`) and `defaults` (schema default as text, for each key named in a step or `when`; `null` is empty, a non-literal default is left out).
