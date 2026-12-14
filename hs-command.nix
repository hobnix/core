# The `hs` command: `hs <command>` runs scripts/<command>.sh from this repo (copied into the Nix store).
# One definition for configuration.nix and install.nix, so a freshly installed server has `hs` from its first boot.
{ pkgs }:
    pkgs.writeShellScriptBin "hs" ''
      set -euo pipefail
      dir=${./scripts}
      # Everything else is scripts/lib/hs.sh (registry.tsv: names, groups, help,
      # completion). Help, the registry and completion only read files and run
      # as the caller; every other command needs root (Incus, ZFS, NixOS).
      # sudo drops the environment, so pass var_* (overrides of a recipe or installer), the
      # language, the caller marker and the choice of the Rust front through.
      case "''${1:-help}" in
        help|-h|--help) exec bash "$dir/lib/hs.sh" "$@" ;;
        motd) shift; exec bash "$dir/motd.sh" "$@" ;;   # reads state files only: no root
        sys) case "''${2:-}" in registry|complete|motd) exec bash "$dir/lib/hs.sh" "$@" ;; esac ;;   # read-only forms: no root
      esac
      if [ "$(id -u)" -ne 0 ]; then
        # no terminal (ssh host hs ..., a script) and sudo would need a password: say so instead of stopping at its prompt
        if [ ! -t 0 ] && ! sudo -n true 2>/dev/null; then
          printf 'hs needs root, and sudo asks for a password but there is no terminal here.\n' >&2
          printf 'Log in with a terminal (ssh -t <server> hs ...), or run it as root.\n' >&2
          exit 1
        fi
        mapfile -t vars < <(env | grep -E '^(var_[A-Za-z0-9_]+|HS_LANG|HS_CALLER|HS_FRONT)=' || true)
        exec sudo env "''${vars[@]}" "$0" "$@"
      fi
      # The Rust front (#1428), only when asked for (HS_FRONT=rust) and only for what is not on the list of commands that stay bash
      # (ADR 0033 D12: installer, first run, unlock, update and its rollback, recovery). hobnix front prints a plan, and this script runs
      # it, so the Rust program starts nothing itself (ADR 0036 SA1). Anything unclear (no hobnix, no plan, an error) is the old way.
      if [ "''${HS_FRONT:-}" = rust ] && command -v hobnix >/dev/null 2>&1; then
        . "$dir/lib/front-stays.sh"
        if ! front_stays_bash "$dir/lib/front-stays-bash.txt" "$@"; then
          export HS_SCRIPTS="$dir"
          if [ -t 1 ]; then tty=1; else tty=0; fi
          plan=()
          mapfile -d "" -t plan < <(HOBNIX_FRONT_TTY=$tty hobnix front "$@" 2>/dev/null) || plan=()
          # the plan: way, HS_PLAIN, the words typed, the flags and the path of the row, then the program and its arguments
          if [ "''${#plan[@]}" -ge 6 ]; then
            [ "''${plan[1]}" != 1 ] || export HS_PLAIN=1
            if [ "''${plan[0]}" = change ]; then
              # a row that changes something: after it, the areas are read again and who did what is recorded (lib/after-change.sh)
              . "$dir/lib/after-change.sh"
              if "''${plan[@]:5}"; then rc=0; else rc=$?; fi
              after_change "''${plan[2]}" "$rc" "''${plan[3]}" "''${plan[4]}"
              exit "$rc"
            fi
            exec "''${plan[@]:5}"
          fi
        fi
      fi
      exec bash "$dir/lib/hs.sh" "$@"
    ''
