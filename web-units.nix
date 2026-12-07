# The units of the web interface (docs/adr/0037-web-server.md, #1429 step 4), shared by install.nix and configuration.nix:
#   hobnix-web   `hobnixd web`, user hobnix-web, no root: owns the web port (the same IPv4 address and port web-serve.py had, no other
#                listener, no firewall change) and forwards every request to web-serve.py on the legacy socket.
#   hs-web       scripts/web-serve.py as root, as before, but on /run/hs-web-legacy/legacy.sock instead of TCP; it still decides everything
#                (sessions, Host check, roles).
#   hobnix-web-values (path)  restarts hobnix-web when a setting of its start file changes, so those settings still need no rebuild.
# Not tested on hardware yet.
{ lib, pkgs, hobnix, hsWeb, scripts, webUi, webPort,
  # HS_WEB_BIND, HS_WEB_SECURE, HS_WEB_TRUST_PROXY: what both processes know of the network in front
  network,
  # the sign-in values of this machine (HS_WEB_WORKGROUP, HS_WEB_REALM, HS_WEB_LOCAL_USER); web-serve.py and hobnixd get them together with
  # the fixed ones of signinEnvironment below (#1430 step 4)
  signin,
  # what the `hs sys` runs need besides the sign-in values, and the PATH (sign-in helpers ntlm_auth, wbinfo and chpasswd, samba's tools):
  # web-serve.py and hobnixd get both
  legacyEnvironment, legacyPath,
  # values the start file is made of that only a rebuild changes (site name, realm): a change restarts hobnix-web
  startTriggers ? [ ],
  # whether this system has the root daemon hobnixd (configuration.nix, not on an edge node; install.nix has none): then it opens
  # the web socket that hobnix-web asks for the values of the sign-in page
  daemon ? false }:
let
  legacySocket = "/run/hs-web-legacy/legacy.sock";
  daemonSocket = "/run/hobnixd/web.sock";
  # ONE set for both writers of the sign-in (ADR 0037 rule 13): web-serve.py while `signin` is not in webRustRoutes, hobnixd while it is.
  # The numbers and paths are the defaults of web-serve.py `Config`.
  signinEnvironment = {
    HS_WEB_WORKGROUP = "";
    HS_WEB_REALM = "";
    HS_WEB_LOCAL_USER = "adminuser";
    HS_WEB_ADMIN_GROUP = "Domain Admins";
    HS_WEB_IDLE_MINUTES = "480";
    HS_WEB_MAX_HOURS = "12";
    HS_WEB_FAIL_DELAY = "1.0";
    HS_WEB_NTLM_AUTH = "ntlm_auth";
    HS_WEB_WBINFO = "wbinfo";
    HS_WEB_CHKPWD = "/run/wrappers/bin/unix_chkpwd";
    HS_WEB_CHPASSWD = "chpasswd";
    HS_WEB_SHADOW = "/etc/shadow";
    # hashes only, so a restart (hs update) does not sign everybody out; the folder is hs-web's RuntimeDirectory
    HS_WEB_SESSION_FILE = "/run/hs-web/sessions.json";
    HS_FIRST_RUN_FILE = "/var/lib/hs/first-run.json";
    HS_LOCKED_MARKER = "/run/hs/storage-locked";
  } // signin;
  web = network // { HS_WEB_PORT = toString webPort; HS_WEB_ROOT = "${hsWeb}"; HS_WEB_LEGACY_SOCKET = legacySocket; };
  # a port below 1024 needs the one capability to bind it; the default 8480 needs none
  lowPort = webPort < 1024;
in
{
  config = lib.mkIf webUi {
    users.users.hobnix-web = { isSystemUser = true; group = "hobnix-web"; description = "Hobnix web interface (no root)"; };
    users.groups.hobnix-web = { };
    # the legacy socket's folder: root writes, the group of hobnix-web enters; nothing else goes in it
    systemd.tmpfiles.rules = [ "d /run/hs-web-legacy 0750 root hobnix-web -" ];

    # ONE process on the HOST (not in Incus: it must work while the storage is locked), as root: it signs people in (Domain Admins through
    # winbind, the local adminuser through unix_chkpwd; only the local one while locked) and wraps `hs sys ...` for the pages.
    # scripts/web-serve.py, tests/web-login.sh. HS_WEB_PORT and HS_WEB_BIND are not used on the socket.
    systemd.services.hs-web = {
      description = "Web interface backend (web-serve.py on the legacy socket of hobnix-web)";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "systemd-tmpfiles-setup.service" ];
      path = legacyPath;
      environment = legacyEnvironment // signinEnvironment // web // {
        HS_CALLER = "web";
        # PrivateTmp gives hs-web its own mount namespace: the unlock (vault mount) must run outside it, in a transient unit
        HS_WEB_UNLOCK_IN_UNIT = "1";
      };
      serviceConfig = {
        ExecStart = "${pkgs.python3}/bin/python3 ${scripts}/web-serve.py";
        Restart = "on-failure";
        PrivateTmp = true;
        NoNewPrivileges = true;
        # /run/hs-web/sessions.json: hashes of the session cookies, so a restart (hs update) does not sign everybody out; a reboot clears /run
        RuntimeDirectory = "hs-web";
        RuntimeDirectoryMode = "0700";
        RuntimeDirectoryPreserve = "yes";
      };
    };

    # The web port, without root (ADR 0037 rules 1 and 12): it reaches its port, the legacy socket and (from step 5) the daemon's socket,
    # nothing of /var/lib/hs, /etc/hs or /etc/nixos. Root writes its start file first (`hobnixd web-values`, the `+` runs it with full
    # privileges): the runtime settings it needs, never a secret. While webRustRoutes is not set, web-values takes the shipped list
    # (#1429 step 6): the skeleton group in Rust where hobnixd runs (it gives the values of the sign-in page), none where it does not.
    systemd.services.hobnix-web = {
      description = "Web interface (port ${toString webPort})";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "hs-web.service" ] ++ lib.optional daemon "hobnixd.service";
      wants = [ "hs-web.service" ] ++ lib.optional daemon "hobnixd.service";
      restartTriggers = startTriggers;
      environment = web // {
        HS_WEB_START_FILE = "/run/hobnix-web/start.json";
        HS_WEB_RUST_ROUTES_DEFAULT = lib.optionalString daemon "skeleton";
      };
      serviceConfig = {
        ExecStartPre = "+${hobnix}/bin/hobnixd web-values";
        ExecStart = "${hobnix}/bin/hobnixd web";
        Type = "exec";
        User = "hobnix-web";
        Group = "hobnix-web";
        Restart = "on-failure";
        RuntimeDirectory = "hobnix-web";
        RuntimeDirectoryMode = "0750";
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        RestrictAddressFamilies = "AF_UNIX AF_INET AF_INET6";
        CapabilityBoundingSet = if lowPort then "CAP_NET_BIND_SERVICE" else "";
        SystemCallFilter = [ "@system-service" ];
        MemoryDenyWriteExecute = true;
        InaccessiblePaths = [ "-/var/lib/hs" "-/etc/hs" "-/etc/nixos" ];
        LockPersonality = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        UMask = "0077";
      } // lib.optionalAttrs lowPort { AmbientCapabilities = "CAP_NET_BIND_SERVICE"; };
    };

    # The daemon's web socket (#1429 step 5, rust/hobnix-daemon/src/web_socket.rs): hobnixd (root, configuration.nix) opens
    # /run/hobnixd/web.sock, sets the folder 0750 and the socket 0660 with the group hobnix-web (systemd makes the folder for root at
    # every start, so the daemon sets the group itself; its poke socket in there stays 0600 root), and closes every connection of
    # another uid than hobnix-web's. It answers `page` and `facts`, the values of the sign-in page that hobnix-web cannot read, and, while
    # `signin` is in webRustRoutes, the session operations (#1430 step 4) with the same sign-in values and helpers as web-serve.py,
    # and the reads and changes (#1431) with the same environment and PATH. HS_CALLER=web is not set on the unit: hobnixd sets it for
    # those runs only (rust/hobnix-core/src/system/scripts/sys_read.rs), its other jobs are not the web interface's.
    systemd.services.hobnixd = lib.mkIf daemon {
      before = [ "hobnix-web.service" ];
      path = legacyPath;
      environment = legacyEnvironment // signinEnvironment // { HS_WEB_DAEMON_SOCKET = daemonSocket; };
    };

    # The settings of the start file (setting_path in scripts/lib/setting.sh): a change restarts hobnix-web, which writes the file anew.
    systemd.paths.hobnix-web-values = {
      description = "Watch the settings of the web interface's start file";
      wantedBy = [ "multi-user.target" ];
      pathConfig.PathChanged = map (key: "/var/lib/hs/settings/${key}") [ "hostName" "webAllowedHosts" "webRustRoutes" ];
    };
    systemd.services.hobnix-web-values = {
      description = "Restart the web interface after a setting of its start file changed";
      serviceConfig = {
        Type = "oneshot";
        ExecStart = "${pkgs.systemd}/bin/systemctl try-restart hobnix-web.service";
      };
    };
  };
}
