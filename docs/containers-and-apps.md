# Containers and apps

How to create containers and VMs, give them a fixed address, limits and storage, keep them safe with snapshots, and install ready-made apps
with recipes and packages.

## Before you start

- A running server with the pool `fast` and the default network: [Install](install.md).
- For storage from the data disks, a share: [Storage and disks](storage-and-disks.md) and [Users and shares](users-and-shares.md).

## Plan an instance

Decide three things before you type anything.

- **Name:** short, lower case, letters, digits and dashes (`photos`). It appears in Incus, in your router and in every command.
- **Address:** pick the fixed address from a range outside your router's DHCP range, so it never clashes with a device that got an
  address automatically. Many people keep one range per purpose (access, apps, tools) so that they can find things later.
- **Storage:** where does the data live?

| Place | Put there |
| --- | --- |
| Inside the instance (pool `fast`) | The app, its database, everything small and fast. Snapshots of the instance include it |
| A volume on `fast` | Data that must be fast and outlive the instance |
| `/bulk/shares/<name>` | Large files **you** edit from a computer: media, downloads, documents |
| `/bulk/sensitive/<name>` | Large files **the instance** manages: backups, archives. Read-only from a computer |

## Create an instance

The guided dialogue asks for what is missing:

```bash
hs ct add
```

Or give everything as options. An empty Debian container:

```bash
hs ct add --kind empty --name <name> --ram 1024
```

A container for Docker (this switches on the three security settings Docker needs inside a container; set them only where Docker really
runs):

```bash
hs ct add --kind docker --name <name> --ram 2048
```

A virtual machine, for software that needs more than a container may do. It gets 2048 MB of memory, 2 cores and 20 GB of disk unless you
say otherwise, because a VM reserves them:

```bash
hs ct add --kind vm --name <name>
```

More options: `--cpu <n>`, `--disk <GB>`, `--ip <address>`, `--profile <vlan>` to join a network other than the default (the one with
`default = true` in `machine.toml`) and `--pool <name>` to put the disk on another Incus storage pool (see "Choose where the disk lives" below). Every new instance starts again after a reboot of the server and has its MAC address pinned.
Check it:

```bash
hs ct list
```

The instance must be running with an address from the container network. `hs status` shows the same list. To test the connection from
inside:

```bash
hs ct <name> exec ping -c 2 1.1.1.1
```

## ISO images for virtual machines

A VM that installs its system itself (Windows, another Linux, a firewall) starts from an installer image, an `.iso` file. The ISO library is
one folder on the server where these images are kept, checked and listed. Add an image from a file that is already on the server (a share,
a bulk folder) or from a URL. The checksum from the download page is part of the command, because it is what tells you the file is the one
the publisher made:

```bash
hs iso add https://example.org/debian-13-netinst.iso --checksum <sha256-from-the-download-page>
```

Not tested on hardware yet.

A local file works the same way (an absolute path; it is copied into the library):

```bash
hs iso add /bulk/data-01/shares/isos/debian-13-netinst.iso --checksum <sha256>
```

The copy or download runs as a background job (`hs job follow <unit>`). Before the image appears in the list, hobnix checks that it is an
ISO 9660 image and compares its SHA-256 or SHA-512 (64 or 128 hex characters) with the one you gave. A wrong checksum deletes the file and
fails the job; the journal shows the expected and the computed checksum. Stopping the job removes the partial file. A plain `http://`
address works but warns: the download can be changed on the way, so prefer `https://`.

When the publisher gives no checksum, say so explicitly. The job then prints the computed SHA-256 so you can compare it by hand, and the
image is listed as not checked:

```bash
hs iso add <file-or-url> --no-checksum
```

List and remove images:

```bash
hs iso
hs iso remove <name.iso>
```

Removing asks you to type the name, and is refused while a VM has the image attached. In the web interface the same is under Apps & VMs >
ISO images. The folder is the setting `isoDir` (default `/var/lib/hs/iso`); put it on a share or a bulk disk when you keep many images:

```bash
hs config set isoDir /bulk/data-01/isos
```

Images already in the old folder are not moved. Do not point `isoDir` at a folder that is unmounted at boot.

### Create in the web interface

**Create** on the Apps & VMs page is one guided flow for every kind (container, Docker, virtual machine). Its steps are: name and kind, resources (memory,
CPU, disk), where the disk lives, the install image (virtual machines only), and network and storage. The panel on the right shows the plan
after every change, with the exact commands, and Start is possible as soon as the plan is allowed. Not tested on hardware yet.

### Choose where the disk lives

Every Incus storage pool can hold the disk of a new instance. The pools and their free space are listed by:

```bash
hs sys ct pools
```

The default pool is the fast one (the SSD). A pool on the bulk disks only appears when someone created an Incus pool there; hobnix does not
create one for you. A new apps pool made with `hs pool` is an Incus pool of its own with the pool's name (`-s <name>`); `default` stays where it was. A disk that does not fit the free space of the pool is refused in the plan. Choose the pool when you create:

```bash
hs ct add --kind vm --name <name> --disk 100 --pool <pool>
```

Not tested on hardware yet.

### Install a virtual machine from an ISO image

With an image from the ISO library (above) the VM is created empty and boots from the image, so you can install any system on it:

```bash
hs ct add --kind vm --name <name> --disk 60 --iso <name.iso>
```

The image is attached read only as the device `install`. After the installation remove it so the VM boots from its own disk:

```bash
incus config device remove <name> install
```

An image that was added without a checksum still works, but the plan warns about it. Some systems need Secure Boot off
(`incus config set <name> security.secureboot=false`); hobnix does not change that for you. Not tested on hardware yet.

## Give it a fixed address

The address comes from your router, which hands it out by MAC address. That holds only when the MAC never changes. `hs ct add` pins it;
for an instance made another way:

```bash
hs mac <name>
```

If you have a UniFi router, store its address and an API key once, and `hs` reserves addresses for you:

```bash
hs net setup
```

```bash
hs ct <name> ip <address>
```

With another router, reserve the address in the router's settings for the MAC that `hs ct list` shows. Restart the instance and check
that the address is the one you chose and that the MAC is pinned:

```bash
hs ct <name> restart
```

```bash
hs status
```

## Change memory, CPU and disk

The memory limit is a ceiling, not reserved memory: the instance uses only what it needs. A limit keeps one app from taking the whole
server. Change several values at once:

```bash
hs ct <name> set ram=2048 cpu=2
```

The disk can only grow:

```bash
hs ct <name> set disk=50
```

`hs ct <name> set` also takes `autostart=on|off` and `docker=yes|no` (restart the instance after changing `docker`). The guided form is
`hs ct <name> edit`; it shows the current values first.

Every `hs ct <name>` command that changes the instance (`start`, `stop`, `restart`, `remove`, `autostart`, `update`, `set`, `edit`,
`ip`, `snapshot`, `restore`, `storage`) takes `--dry-run`: it shows what would happen and changes nothing. An unknown or misspelled option
is refused. `remove` always asks you to type the name. Not tested on hardware yet.

### Start at boot

```bash
hs ct <name> autostart on
hs ct <name> autostart off
```

`off` removes the setting, so Incus restores the last state. An instance made before this change may carry `boot.autostart=false`, which means "never at boot" (the list shows `false`); run `off` once to turn it into an unset key. There is no migration.

On starts the instance at every boot. Off removes the flag instead of writing `false`: Incus then restores the state the instance had before
the shutdown, so a running one comes back and a stopped one stays stopped. To stop an instance and keep it off at boot, use the Stop plan on the
Apps & VMs page ("also keep it off at boot"). After `hs unlock` the instances with the flag on start. Not tested on hardware yet (the reboot).

## Add storage

Mount a folder of the data disks into the instance. The kind is `fast` (a volume), `shares` or `sensitive`:

```bash
hs ct <name> storage add shares <share> /srv/<share>
```

A volume of the kind `fast` (`hs ct <name> storage add fast <volume> /data`) is in the backup when its instance is; `hs backup volumes` shows it, `storage add` says it after the add, and [Backup and recovery](backup-and-recovery.md#volumes-attached-to-an-instance) shows how to restore one into a new volume.

Add `--readonly` for a read-only mount. On a `zfs` server the user ids of the instance are shifted onto the disk: user 1000 inside is the
owner of the share, and root inside is root. To let one user of the instance write as the owner instead, map it 1:1; only one user per
instance can be mapped, and root cannot:

```bash
hs ct <name> storage add shares <share> /srv/<share> --as 1000:100
```

On a server with `bulkType = "snapraid"` a share is always mounted this way (user 1000, group 100 when you give nothing). What is
mounted is not part of the instance's snapshots. List and remove mounts:

```bash
hs ct <name> storage list
```

```bash
hs ct <name> storage remove <device>
```

Creating the shares themselves, and who may open them, is in [Storage and disks](storage-and-disks.md) and
[Users and shares](users-and-shares.md).

## Snapshots and updates

A snapshot is a frozen state to come back to. It takes a second and costs nothing at first. Every instance also gets one every night,
kept for seven days. Take one before every change:

```bash
hs ct <name> snapshot before-update
```

```bash
hs ct <name> snapshots
```

**Going back loses everything changed since, and it only works to the newest snapshot:** to go back further, the newer snapshots are
deleted first (add `--dry-run` to see which). Mounted storage is not rolled back.

```bash
hs ct <name> restore before-update
```

Update the software inside an instance (a snapshot is taken first):

```bash
hs ct <name> update
```

Update every running container in one go, with a report and the way back:

```bash
hs ct update-all --dry-run
```

Drop `--dry-run` to do it. For a shell, one command, the journal or the console:

```bash
hs ct <name> shell
```

`hs ct <name> exec <command>`, `hs ct <name> logs [lines]` and `hs ct <name> console` (leave with `Ctrl+a q`) work the same way. To delete
an instance with its snapshots (the mounted folders stay) you type its name to confirm:

```bash
hs ct <name> remove
```

### One change of an instance at a time

Every change of a container or VM by `hs ct` or the instance pages of the web interface locks it until the change is done: create, start,
stop, restart, settings, storage, snapshots, update and remove. Meanwhile another change of the same instance is refused at once and names
the command or job in the way. From the web, no job is started then. Other instances are not affected. While any instance is locked,
`hs update`, `hs rebuild` and `hs system rollback` are refused too.

- `hs ct <name> remove` locks the instance before it asks for the name. A busy instance is refused before you type, and the lock stays
  while the question is open.
- `hs ct <name> update` locks it from the snapshot until the software update inside has ended. This can take minutes. When you say yes
  to running it as a background job and the instance is busy, no job is started.
- `hs ct update-all` locks one container at a time. It starts also when one of them is busy, from the web and as a background job from a
  terminal: that one fails and names the job, the others are updated. The result says that this run made no snapshot of the busy one.
- Lists, plans and `--dry-run` take no lock. `shell`, `exec`, `logs` and `console` take none either.
- `hs share add <share> --ct <instance> <path>`, which also mounts the new or an existing share, locks that instance before it creates
  anything. For a busy one nothing is created. From the web, no job is started then. Without `--ct` it locks no instance.
- `hs mac` and "Pin MACs" in the web interface lock only an instance whose MAC address is not pinned yet, one at a time. A busy one does
  not stop the others: they are pinned, then the command fails and names each busy instance and what holds it.
- The nightly MAC pinning (03:30) waits for busy instances, at most 30 minutes for the whole run. If one is still busy then, it fails with
  its name and you get the failure message. During a pool change it leaves a busy instance to the next night without a failure.
- Deleting a share (`hs sys shares delete`, the web interface) locks every instance that mounts the share or a folder in it, after it has
  taken the storage lock (a share on a data pool) and before it detaches the first one. If one of them is busy, nothing is detached or renamed. From the web, no job
  is started then. The plan and `--dry-run` take no lock.

When a change is refused, wait until the job it names is done (`hs job running`) or end it, then run your change again.

Not tested on hardware yet.

## Install an app with a recipe

A recipe is a package that sets up one app in its own container or VM and connects it to the server. List them:

```bash
hs recipe --list
```

Run one. A recipe asks a few questions the first time (network, memory, port, address): Enter keeps the value in brackets. Without a
terminal the defaults are used.

```bash
hs recipe <name>
```

The answers are kept per container, so a second run asks nothing and only repairs or updates what differs. Useful variations follow.

To see what a recipe would do, without changing anything:

```bash
hs recipe <name> --dry-run
```

To see what an update would change, piece by piece (`current` or `would update`; only recipes that name their pieces can say, the others
tell you so):

```bash
hs recipe <name> --check
```

To see or change what happens when an app has an update (`notify` mentions an offered update in the weekly summary, `pinned` never offers one; nothing is updated by itself). The app catalog shows the version each app runs next to its package version. Not tested on hardware yet.

```bash
hs apps policy <instance>
hs apps policy <instance> pinned
```

To be asked the questions again:

```bash
hs recipe <name> --ask
```

To give answers up front, for example the port, memory and address:

```bash
sudo RECIPE_PORT=8080 RECIPE_RAM=2048 RECIPE_IP=192.168.1.25 hs recipe <name>
```

To run a recipe a second time under a container name of its own, for a second instance of the same app:

```bash
hs recipe <name> --name <container>
```

In the web interface, the **App catalog** has a button per recipe that opens a step wizard: one page per group of questions, then the container name, then a
review with the plan the server would run. Back and Next move between pages; Start is only on the review. A password you type goes into the
container only, never into an argument or the log, and the review shows it as "set". A recipe that needs a person at a terminal shows the command
to run instead. Recipe authors group questions with `# step: ID|label` and `# help: ID|text` header lines and a 7th field on an `# ask:` line
(`hs sys recipes steps <recipe>`); a recipe without them shows all questions on one page. Not tested on hardware yet.

A recipe ends with a short text that holds only the clicks that cannot wait (creating the first account, for example). What the app does
and how to use it is in its own guide: open the **Docs** page of the web interface and look in the group **Apps**. A guide is shown
there while its package is installed.

The web interface runs recipes too: **Apps & VMs > App catalog** shows the list with a form for the questions. A recipe that needs a person at a
terminal (one that asks you to type a password into a setup) says so and runs only from the command line.

### While a recipe is running

A recipe locks each container or VM it changes, from its first change to its end, also while it waits for your answer. For an app that
runs inside Docker this is the container `docker`, so two such apps cannot be installed at the same time. Meanwhile these refuse and name
the install: `hs update`, `hs rebuild`, `hs system rollback`, applying a package bundle or a blueprint, changes by `hs docker` to the
container `docker`, `hs remote attach` and `detach`, `hs backup restore ct`, and every change of that instance by `hs ct` or the
instance pages of the web interface. The pause of a storage incident leaves a locked instance out and says so. `hs unlock` does not start
Incus while an instance stays locked.

Finish the install (answer its question, or end it), then run the other command again.

A recipe that reaches an instance another command is changing stops there and names that command. In a recipe with two containers, what it
did to the first one stays. Run the recipe again when the other command is done. `--dry-run` and `--check` take no lock.

An older version of the domain controller app is refused at its own rebuild step. Run `hs rebuild`, then the recipe again.

Not tested on hardware yet.

A recipe that has a web page registers it as a service. While a reverse proxy is set (`reverseProxy`), it asks two more questions for
a service that may be public: "Make '<title>' public?" (default no) and, on yes, "Public name?" (default `<service>.<first entry of
proxyDomains>`). The answers are stored in `/var/lib/hs/recipe-<container>.conf`. Preset them with `RECIPE_PUBLIC_<NAME>=yes` and
`RECIPE_PUBLIC_NAME_<NAME>=media.example.org` (terminal), or `--set PUBLIC_<NAME>=yes` through `hs sys recipes plan|start`. Admin pages never
ask. A recipe only registers the wish: the route appears with `hs services apply`. Not tested on hardware yet.

Two rules hold for every recipe. An admin page (Incus, the reverse proxy, a Docker manager, the dashboard, the docs, Grafana) never gets a
public route. And nothing becomes public by itself: reaching a service from the internet is a separate, deliberate step with
`hs services`, which asks you to type the host name.

### Paths, login and headers of a public service
A service descriptor (`/var/lib/hs/services.d/<name>.toml`) can say more than "public". Not tested on hardware yet.
- `public_paths`: the only paths a public route may reach; the root of the host is a dead end.
- `blocked_paths`: paths that answer with an error page (Zoraxy, probably 502) or 403 (`traefik-public`), even when another service would serve them. Not tested on hardware yet (Zoraxy).
- `auth = "authentik"`: visitors log in first. The service named `authentik` must exist, else the plan shows `blocked` and the service gets no route. `auth_skip` lists paths that stay open (for example an API).
- `request_headers`, `response_headers`: `"Name: value"`, at most 8. They are not secrets: the file is readable by everyone.

```bash
hs services plan
```

The plan shows what the proxy will do. A proxy that cannot render a key (Zoraxy: headers and login) gets a `manual` row; set those by hand. With `reverseProxy = traefik-public` all keys are rendered (see the guide of the gateway proxy).

## Install, check and remove an app (the app catalog)
The app catalog installs and removes recipes in one flow. The commands behind it are `hs sys apps ...` (machine-readable, the web interface
calls them); you do not type them. Not tested on hardware yet.

### Install
Press **Install** on a package. One dialog shows, in this order:
1. **The plan.** Read only, nothing is installed: the version and release that will be installed, what it creates (container, share, ports),
   what it needs (each need is present or missing) and whether it takes long. A package from a repository you added asks you to type its name.
2. **The questions** of the recipe. A question you already answered in the form is not asked again.
3. **The steps** as a list: `read` (fetch the release shown in the plan), `needs`, `ask`, `run` (one line per phase of the recipe),
   `check` (the health the app declares). If a newer release came out since the plan, the install stops; open the plan again.
4. **The result:** the **Open** button, where the data lives and how it is backed up.

### When an install fails
The dialog names the step ("failed at run: configure") and shows the last lines of the log. Two buttons:
- **Retry** starts again at the failed step. The answers you gave are kept. A failed phase of the recipe runs again as a whole.
- **Remove what was created** shows a plan first, lists only what this run made (container, route, fixed address, share) and asks you to type the
  name of the app. It never touches what existed before the run.

### Remove an app, keep or delete the data
**Remove** shows a plan: what goes and what stays. The data is kept by default.

**Deleting the data cannot be undone.** Choose **Delete the data** and type the name of the app twice (once for the app, once for the data).
Data inside the container goes with the container. Data in a share or volume the install created is deleted only when you choose it.
An app installed before this release has no record of what its install created; its plan lists only the container and its service
description, and **Delete the data** is refused.

Remove, and Remove what was created, lock every instance they change before the first step: the app's own and, when the data is deleted,
each instance that has the share mounted. When another command is changing one of them, nothing is removed and the message names that
command; from the web no job is started. Deleting a share on a data pool also waits for a running parity sync or cache mover, up to 10
minutes. Not tested on hardware yet.

### States and health
Every package has a stage: `available` (in a repository, not on this server), `installed` (the signed copy is here, nothing set up),
`on` (the container exists) and `running` (the container runs and its declared health check passes). Flags next to it: an update
exists, the release waits for a newer core, the repository is gone, a rebuild is pending, an install failed, or the app is unhealthy. For a recipe
the stage belongs to each instance. List the recipe rows:

```bash
hs sys apps list
```

An app without a declared health check counts as healthy while its container runs.

### App version and policy
The app catalog shows the version of the app itself next to the package version and says when the release offers a newer one. The policy of an
app decides what happens then. `notify` (the default) mentions it in the weekly summary; `pinned` never offers it. Nothing updates by itself.

```bash
sudo hs apps policy <instance> pinned
```

Without a value the command shows the current policy.

### Several instances of one app
A package that declares `instances = "many"` can be installed again under a name `<package>-<word>` (lower-case letters, digits, dashes;
unique among containers and services). The plan checks the name. Ports and the fixed address are asked again. A package with `instances = "one"`
(the default) refuses a second install. The package is installed once; each instance has its own stage, health and policy.

## Install packages from a repository

Recipes and extensions are both packages. They come from repositories. The project's one repository, `official` (hobnix/official), is there
from the start: a server reads its signed index, and the packages it names, pinned to a commit and a hash. The old repositories `recipes`,
`extensions` and `capabilities` are frozen. A server that still has packages recorded from them moves them to `official` by itself on
`hs update` (or `hs pkg repo migrate`): the version, the copy and the running app stay as they are, nothing is downgraded, and a repository
you added yourself is never touched. A package `official` does not list (for example `docker`) stays installed and gets no updates;
`hs pkg repo migrate` says so. If the index cannot be reached, the move waits for the next `hs pkg fetch`. You can add more repositories.
Not tested on hardware yet.

In the web interface this is the **Marketplace** page: every package of every repository with its state (not installed, installed, update),
Install / Update / Remove, and a Repositories tab to add or remove a repository. Adding a repository asks for its public signing key and for
the repository name to be typed. Not tested on hardware yet. The commands below do the same.

**Versions.** The page of a package lists the versions that the signed index of its repository names: the newest one and at most 10 older
ones, each with the day it was first published, its change text, and whether the repository withdrew it (with the reason). That need not be
every version ever published, and a repository without a signed index has no list. An older version cannot be installed from the page. The
same data: `hs sys pkg history <name> --repo <repository>`. Not tested on hardware yet.

**Fits this server.** An app that is not installed says on its card and on its page whether it fits: the memory and disk space its package
states are compared with what this server has. Memory is compared with what is free now and with the total, disk space with the free space
of the storage pool where the disk of a new container goes (files on shares are not counted). The page lists each figure, and also what the
install sets up first (Docker, Tailscale) and whether a graphics card is there when the app can use one. These are the package's own
figures, for one app at a time: they do not promise that the install works. With ZFS the free memory can look smaller than it is, because
the file cache counts as used, so too little free memory is a note and only more than the total is "does not fit". A package that states
neither memory nor disk space says "Memory and disk not stated", never "fits". Not tested on hardware yet.

```bash
hs pkg list
```

The list shows each package with its version and the version last applied here. Personal recipes (built around one setup) are hidden
unless you add `--all`. Find out whether something is newer:

```bash
hs pkg updates
```

Look at what the repositories offer, after refreshing them:

```bash
hs pkg fetch
```

```bash
hs pkg available
```

```bash
hs pkg install <name>
```

An installed package is a read-only copy. A package runs as root on your server, so an update shows you what changed first and asks:

```bash
hs pkg update <name>
```

In the web interface, use **Update** on the package in the Marketplace. If the new release asks for permissions that the installed one does not have, the plan lists each of them and you type the package name to accept them. If the release changed after you read the plan, the update is refused: read the plan again. **Update selected** and automatic updates never accept new permissions; update such a package with its own button. Not tested on hardware yet.

A package update does not touch a running app. For a recipe it replaces the package files; run `hs recipe <name>` to apply them.
`hs pkg remove <name>` forgets the package files only, never a container or data. It refuses while the package is switched on (`hs ext disable <name>` first) or while another package that is on needs it, and it asks you to type the name. If the server already has a generated capability list (`/var/lib/hs/generated/`), it is rewritten without the package. See the plan first with `hs pkg remove <name> --dry-run`. Not tested on hardware yet.

A package says which core it works with in `requires_core = ">=N"` (the API level in `scripts/lib/api-level`) and, when its author says so, `requires_core_max = M`, the highest level it works with. `hs pkg install` and `hs pkg update` refuse one that needs a newer core than your server has (run `hs update` first) and one that does not support your core yet (wait for a newer release of the package). The Marketplace shows such a release as waiting. When an `hs update` raises the level above what an installed package supports, `hs update` names the package; it stays installed and keeps running, nothing is removed or switched off. Not tested on hardware yet.

A third kind of package is a capability: an optional part of the server itself, which may carry a Nix module and options. It comes from a default repository (`official`) and is built in by `hs rebuild`. `hs pkg list --kind capability` lists them and `hs sys pkg capabilities` shows what the repositories offer. A capability that has a module may come only from a default repository. Install, switch on, rollback and removal are in [Operations](operations.md#optional-parts-from-hobnixcapabilities). Not tested on hardware yet.

Add a repository of your own (a typed repository name confirms it; releases must be signed with a key you trust):

```bash
hs pkg repo add <name> <url> --key <allowed-signers-file>
```

A repository that publishes a signed index is added with `--index <address>` (the key must list the namespace `hobnix-index`): `hs pkg fetch` then verifies the index, refuses an older one than it already has, and the version of a package is the one in the index. Before an install the files of the pinned commit are checked against the hash in the index, and a withdrawn (yanked) version is neither offered nor installed. Not tested on hardware yet.

### Where the index comes from

The signed index of `official` is read from the address in `config/package-repos.toml` (`index`, today
`https://packages.hobnix.dev/official/index.json`). The signature is over the content, so the host that serves it can change without a trust change.
A timer, `hs-pkg-refresh`, fetches it once a day (at a random time within six hours, and 15 minutes after boot). `hs update` does the same. When the
index changed, the update count in the top bar and the Marketplace read again without a reload; when it could not be fetched, the reason is kept.
Fetch it by hand with `hs pkg refresh`, and read the state with `hs sys pkg index` (`last_ok`, `last_try`, `error`, `expires`; times are epoch seconds,
`-` is unknown). After three days without a successful fetch, or once the index has expired, `hs pkg list` prints a warning and the web interface shows a banner at the top of the page (also when the very first fetch failed). One push message goes
out when the index is less than three days from expiring. Installed packages keep running. Check the timer with `systemctl list-timers hs-pkg-refresh`
and `journalctl -u hs-pkg-refresh`. Not tested on hardware yet.

`hs pkg repo list` and `hs pkg repo remove <name>` show and remove them. (The Marketplace only adds signed repositories; `--unsigned` is
for the command line, and a repository without signatures lets its owner run code on your server.) Extensions are switched on and off with `hs ext enable <name>`
and `hs ext disable <name>`, and `hs ext list` shows them.

## Write a package of your own

A package is a folder in a checkout of a package repository: `recipes/<name>/` and `extensions/<name>/` in
hobnix/official, or the same layout in a repository of your own. `hs pkg new` writes one that passes the checks as it is. Run it inside
the checkout (or name it with `--dir <path>`):

```bash
hs pkg new my-app --template recipe --title "My app: what it does"
```

A recipe gets `package.toml`, `run.sh` (creates the container `my-app` and runs one step in it), and `guide.md`. An
extension (`--template extension`) gets `package.toml`, `capability.toml` with one web read, `commands.tsv` with `hs ext <name> list` and
its data twin `hs sys ext <name> list`, `list.sh`, `NOTES.md`, and `guide.md`. Both get an entry in `index.toml` with the
version `0.1.0`. The command never overwrites: a folder or an index entry with the same name stops it. A template for capabilities follows
with the service extensions.

In the web interface the **Package builder** (Marketplace, button at the top) is a form for the manifest of a new app or extension. As you type it
makes the `package.toml` text and the server checks it with the same rules as `hs pkg validate`; problems appear next to the field. It checks the manifest only
(the script and its header lines are checked when the package is built) and saves nothing yet: copy the text into your package. Editing the code and
publishing from the browser are planned (ADR 0020). Not tested on hardware yet.

Replace the example step or command with your own, keep the header lines of `run.sh` and `package.toml` in step, then check the package
(`<core>` is the checkout of the core, `/etc/nixos` on a server):

```bash
python3 -I <core>/scripts/pkg.py repo-check .
```

The repository's CONTRIBUTING.md has the rest: versions, branches, releases. Not tested on hardware yet.

## Apps in Docker

When the capability `docker` is on, the locked container `docker` holds apps that are
Compose projects. In the web interface they are on the **Apps & VMs** page, under the
row `docker` (filter **Provider: Docker**):

- Every app shows its state, how many of its containers are running, its address and
  published ports, and the recipe that set it up. Its own page also shows the images and
  whether it is managed by the web interface (`web`), by a recipe (`recipe`) or created
  by hand (`other`).
- Start, stop or restart an app from its row or its menu, or from its page.
- **Pull** fetches newer images and recreates the containers; it runs as a
  background job because it can take a while.
- The **Logs** tab of the app page shows its Compose log. Log output may hold
  secrets, so it is never cached by the web interface.
- The locked `docker` row shows how many apps it holds and can be closed and opened.

### Edit an app

Open the **Compose** tab of an app (`/apps/docker-app/<app>/compose`) to edit it, or press
**New Docker app** to open the editor for a new one (`/apps/docker/new`). The compose file is on the
left and the real text of the `.env` file on the right; on a phone they are stacked. The page
is for administrators only, so the env file is shown as it is and fully editable. Values of
keys whose name contains PASS, TOKEN, SECRET or KEY are hidden until you press **show** on
that line. The editor completes compose keys, marks YAML errors and unknown keys, a missing
`${VARIABLE}`, a port that another app already publishes and a name that is taken. **Test**
checks both files on the server without changing anything (`docker compose config`, the port
and container-name owners, bind sources that do not exist) and shows every problem at its line
in the panel; what has no line (for example an error of Docker without a line number) appears
in a banner above the panels. **Save** writes both files and leaves the running app as it is;
**Apply** writes them and recreates the app. Both run the Test first and show their plan (the
env names that are set, changed or removed, never their values) only when the Test found no
error; warnings do not stop them. If the app changed on disk meanwhile, a banner offers
**Reload** (your edits are lost). An env file over 64 KiB is not shown: edit it in a terminal, and
Apply keeps it as it is. The page shows "Changed, not saved yet." and the browser warns before you close or reload the tab with unsaved changes (moving to another page inside the interface does not warn yet). The env text is
read fresh each time, never kept in the web cache, a log or the browser storage. On **New app**,
**From docker run** takes a pasted `docker run ...` command and fills both panels (and the name,
if empty): `-p`, `-v`, `--restart`, `--network`, `--user`, `--cap-add`, `--device`, `--gpus` and
more become compose keys, every `-e` value goes to the `.env` panel. A flag that is not converted
stays as a `# not converted:` comment and a warning, and a named volume becomes a folder next to
the compose file. Check the result, then Test and Apply. Not tested on hardware yet.

#### Bind a share into an app

**Bind share** (top right of the editor) adds one volume line to the service your cursor is in.
Choose the share, an optional subfolder and the path inside the container; **Read only** adds
`:ro`. Docker sees a share at `/shares/<share>`. A share that Docker has already is inserted at
once. Otherwise the second step gives the share to Docker first: it shows the plan, and a local
share changes the user mapping of the container `docker`, which **restarts Docker and with it
every app in it** (the plan lists the running apps). The line is added when that job has ended.
Docker has one fixed user for all shares (the one it maps already, else `1000:1000`); the page
warns when the `PUID` and `PGID` in the app's `.env` are different. A share of another server
is read only. While you type, the editor warns about a `container_name` that another app
uses, a bind source that is not in a share (it lives on the container disk of Docker), and a
read-only mount without `:ro`. Inside a `volumes:` entry it completes the mount paths and then
the folders of the share, and `${` completes the names of the `.env` panel. Not tested on
hardware yet.

### Creating and editing apps

Apps marked `web` are created and edited on this page: **New app** opens the
editor with a small Compose template and an empty `.env`. The compose file is
sent as is; secrets go into the `.env` text of the editor. Each save is checked for an optimistic revision: if the
app changed meanwhile the editor keeps the text and offers **Reload**.

A failed update restores the previous compose and env files and starts them
again. **Rebuild** runs `docker compose up -d --build --pull always` and needs
any Dockerfile or build context in the folder of the app (`apps/stacks/<app>` in the share `apps`, or the older `/opt/apps/<app>`). **Delete** takes a
snapshot of `docker` first and stops and removes the containers after you type the
app name. **Delete** keeps the folder of the app: the app stays in the list with the state
`stopped` (a folder with a compose file and no container), can be edited, and **Start**
brings it up again with `docker compose up -d`. **Delete with data** also removes the folder of the app
(the config and the data).

### Files changed on disk, and containers hobnix did not start

Compose files and `.env` files can also be changed outside the page, for example over Samba in the share `apps`. Nothing starts by itself.
`hs sys docker apps` (the page reads it) compares the files in `apps/stacks/<app>` and `apps/recipes/<app>` with the running containers
(`docker compose config --hash '*'` against the label `com.docker.compose.config-hash`) and adds a last column `files`:

| Value | Meaning |
|---|---|
| `same` | the containers run what the files say |
| `changed` | the files changed after the containers were made: Apply (`recreate`, up -d) starts the new version |
| `new` | a folder with a compose file and no containers yet |
| `invalid` | `docker compose config` reports an error in the file, or the name exists in both `stacks/` and `recipes/`: fix the files first |
| `-` | old apps in `/opt/apps`, unmanaged containers, or the hash could not be read (never shown as changed) |

A container that was started by hand (`docker run`) has no Compose project. It is listed as an `unmanaged` row and can only be looked at.
The open editor reads `hs sys docker rev <app>` every 30 seconds to notice a change on disk and shows the banner "This app changed on
disk"; it never reloads by itself.

In the web interface the list shows the chips "Changed, not applied" and "New, not started" next to the name, with an Apply button that
opens the plan of `recreate` (`docker compose up -d` from the folder: it never removes a volume, and it pulls or builds only images that are
not in Docker yet). When images are missing, for example after the app moved to a new Docker container, the plan names them and the recreate
runs as a background job under Jobs. Not tested on hardware yet. For `invalid` files Apply is disabled and says why. "Unmanaged" rows
have no Start, Stop or Edit. The editor also warns when a `user:` of a service differs from the user Docker maps for all shares.

Giving a person access to a share that holds a `.env` file (the share `apps` always) shows a warning in the plan: those files can
contain passwords and keys of apps.

Not tested on hardware yet. The flag `--hash` of `docker compose config` is unverified on Compose 2.26.1; without it every app shows `-`.

### Private registries (Apps & VMs > Docker registries)

An image from a private registry (for example `ghcr.io/you/app`) needs a login. Add it
on **Registries** (or `hs docker registry add ghcr.io --user <user>`; the token is asked
for, never put in a command line). For GitHub use a classic token with `read:packages`
only. The token is tested with a login, then kept in the vault
(`/var/lib/hs/docker-registry-<host>`); the list in `/var/lib/hs/docker-registries.tsv`
holds only the host and the user.

A pull, a rebuild, a save of an app and the pull of a recipe app give the token to the
container for that one command, in a throwaway Docker config on tmpfs that is deleted
afterwards. Nothing is left in `/root/.docker` and nothing in the backups of the container.
While the vault is closed these actions are refused with the fix `hs vault open` (a
terminal: the web interface cannot open the vault); start, stop and restart never need the
token. `hs docker registry list` shows each registry as `ok`, `locked` (vault closed) or
`missing`. Remove a login with `hs docker registry remove <host>` after typing the host.

Not tested on hardware yet.

### Move an app from Arcane by hand

Copy its compose file, put the secrets into the env fields, save it here, then
stop it in Arcane. Remove Arcane later with `hs ct arcane delete`.

Not tested on hardware yet.

### Import a compose file

Take a `docker-compose.yml` from the internet or from another server and make it an app of Docker:

```bash
hs docker import ./docker-compose.yml --name myapp --env-file ./.env --dry-run
hs docker import ./docker-compose.yml --name myapp --env-file ./.env
```

Use `-` instead of the file name to read the compose file from standard input (then confirm with `--yes --confirm myapp`). The plan comes
first and always: the services and images, the published ports, the volumes (a bind mount inside the app folder is fine), the networks,
the **names** of the environment variables (never their values) and every key hobnix does not import or has not tested ("not
imported/untested": it stays in the file as it is, it is never dropped silently). Named volumes cannot be mapped: change them to a
`./data/<name>` bind mount. Nothing starts before you type the name of the app (`--yes --confirm <app>` in a script); `--dry-run`
prints the plan only (exit 0 when the import would be allowed, 1 when it is refused).

Some settings are dangerous. Never imported, even with `--allow-risky`: the Docker socket (`docker.sock`), `privileged: true` and a
bind mount of `/`, `/etc`, `/proc`, `/sys` or `/boot`. Imported only with `--allow-risky` and the typed name: `network_mode: host`,
`pid`/`ipc: host`, `cap_add` of `SYS_ADMIN`, `NET_ADMIN` or `ALL`, devices other than `/dev/dri`, a bind mount outside the app folder,
`security_opt` with `unconfined` and `userns_mode: host`. The app is created in the same way as one made in the web editor
(`apps/stacks/<name>`), which checks the file once more; `--job` runs the start in the background. This is a command only: the web
interface has the editor for the same job.

### Import an Unraid template

Unraid's Community Apps are XML templates. Turn one into a compose draft and let the compose importer above do the rest:

```bash
hs docker import-unraid ./plex.xml
hs docker import-unraid ./plex.xml --name plex --out ./plex-draft
```

The first line prints the plan only. It lists the image, the published ports, the volumes (only folders under `/mnt/*/appdata`
map, to `./data/<name>` in the app folder), the **names** of the environment variables, the WebUI address and everything the draft
cannot carry over: other host paths (your array shares), devices other than `/dev/dri`, a host or custom network, privileged
mode, `ExtraParams` and `PostArgs`. Values of masked variables, and of names that look like secrets, are never copied; they go as
empty lines into `app.env`. With `--out <folder>` the draft (`docker-compose.yml`, `app.env`) is written into a new folder; an
existing folder is never overwritten and nothing is started. Then run `hs docker import <folder>/docker-compose.yml --name <app>
--env-file <folder>/app.env`, which shows its own plan and asks for the app name. Files you copy from Unraid keep its owner (user
`nobody`, id 99:100): check the owner of `./data`.

Not tested on hardware yet. UNVERIFIED: only the test templates in `tests/fixtures/unraid/` were used, no real Community Apps
template.

### Look into a Proxmox vzdump archive

```bash
hs ct import-vzdump ./vzdump-lxc-100-2026_11_01.tar.zst
```

Read-only: the archive is streamed, only its `etc/vzdump/pct.conf` is read, nothing is unpacked or created. The plan shows how cores,
memory, nesting and the root disk would map onto an Incus instance, and lists what does not map (network cards, mount points, raw LXC
settings, privileged containers). A VM archive (`.vma`) is only recognised: converting its disks is a separate decision. **The
restore itself is not built**; the plan for it is docs/adr/0024-import-proxmox-vzdump.md.

Not tested on hardware yet. UNVERIFIED: only small archives built by the tests were used, none from a real Proxmox.

Not tested on hardware yet.

### Create an app with the guided wizard

On the Apps & VMs page choose **Guided Docker app** in the menu (or press **Guided** on the New app page). The wizard asks one question per screen, in the same frame as the
other wizards: the image and the app name, the ports, the folders (a share, or a folder next to the compose file), and the settings
(variables). The last screen shows the `docker-compose.yml` and the `.env` it wrote, as plain text, and **Open in editor** opens the
usual New app editor on exactly that text. The wizard adds nothing you did not answer: a published port is one line under `ports:`, a
folder one line under `volumes:`, every variable one line in `.env` that the service reads with `env_file: .env` (a password never
lands in the compose file). It saves and starts nothing; the editor's Test, Save and Apply do, and its completion for shares and for the variables in `.env` works on
the handed-over text as on any other. A share that Docker does not see yet is named on the last screen: **Bind share** in the editor shows
the plan for it. The text is passed to the editor in memory only, never kept in the browser's storage.

Not tested on hardware yet. The text it writes is checked by the tests of the generator (`tests/web-docker-editor.mjs`); the page itself was not run in a browser.

### Move the apps of an older server into the share apps

Apps made before the share `apps` existed live in `/opt/apps` inside Docker. Move them once:

```bash
hs docker move-apps --dry-run
hs docker move-apps
```

The plan lists every app with its new folder (`apps/stacks/<name>` when it has the `.hs-webui` marker, else `apps/recipes/<name>`) and
its size, and refuses when a target folder exists already, when the SSD pool is too full for a copy or when the share `apps` is not
mounted in Docker (`hs docker enable` fixes that). It takes a snapshot of `docker`, asks you to type `docker` and offers to run in the
background. Each app is stopped for a short time, copied, its compose file rewritten (the paths that start with `/opt/apps/<name>`;
the old file stays as `docker-compose.yml.prev`) and started from the share. Only then the old folder is renamed to
`<name>.moved-<date>`. An app that does not start is stopped again and started from `/opt/apps`; the other apps go on, and the
failed copy stays next to the target as `<name>.failed-<date>`.

Look at your apps. When all is well, remove the old folders (you type `docker` again):

```bash
hs docker move-apps --finish
```

`hs update` never moves apps by itself.

Not tested on hardware yet.

### Give the apps in Docker the graphics chip

Hardware transcoding (Jellyfin, Plex, Tdarr in Docker) needs `/dev/dri`. The container `docker` is locked, so you cannot add the
device by hand; `hs docker gpu` does it:

```bash
hs docker gpu on --dry-run
hs docker gpu on
```

The plan names the chip (the first Intel or AMD chip the server has; pick another with `--pci <address>`, the plan lists the
addresses when there are several) and the group `render` of the container `docker` that owns `/dev/dri` inside it. Nothing
restarts. All apps in Docker share the chip. Afterwards `hs docker gpu` prints the two lines an app needs in its compose file, for
example:

```yaml
services:
  jellyfin:
    devices:
      - /dev/dri:/dev/dri
    group_add:
      - "993"   # the gid hs docker gpu prints
```

An app sees the chip once it is created again (`docker compose up -d`). `hs docker gpu off` removes the device after a plan; apps
that use it fall back to the CPU. An NVIDIA card is not covered by this command yet; an app that needs it runs in its own
container. Not tested on hardware yet.

## Check that it worked

```bash
hs ct list
```

Every instance you made is `RUNNING` with the address you expect and a pinned MAC. For an app, open its address in a browser (the recipe
printed it) and see `hs doctor` for anything else that needs attention.

## If something goes wrong

| Symptom | Cause | Fix |
| --- | --- | --- |
| The instance gets no address | The network does not reach your router, or there is no DHCP | Check `vlans` in `machine.toml` and your router; then `hs rebuild` |
| It has an address but no internet | Traffic is blocked at the router, or the host firewall drops bridged traffic | Check the router's rules for that network |
| The address changed after a reboot | The MAC was not pinned, or the reservation sits on an old router entry | `hs mac <name>`, then reserve the address for that MAC |
| Docker does not start inside a container | The Docker security settings are missing | `hs ct <name> set docker=yes`, then `hs ct <name> restart` |
| An install stops with `killed` | Not enough memory | `hs ct <name> set ram=4096` and run it again |
| No space left in the instance | The disk is too small | `hs ct <name> set disk=<GB>`; keep large data on `bulk` |
| A file in a share cannot be changed from Windows | The instance wrote it as root | Mount the share with `--as` for the user the app runs as |
| `hs recipe <name> --check` says the recipe does not report its pieces | That recipe cannot say yet | Use `--dry-run` instead |

## Next

- The guide of the app you installed, on the **Docs** page in the group **Apps**.
- [Storage and disks](storage-and-disks.md): shares, pools and disk health.
- [Backup and recovery](backup-and-recovery.md): back up the instances too.
