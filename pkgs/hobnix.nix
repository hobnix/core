# The Rust part of the core (rust/, docs/adr/0001-rust-strangler.md): the `hobnix` program that registry rows named rust:<subcommand> run.
# Locked dependencies, built offline. After changing a dependency in rust/Cargo.toml refresh rust/Cargo.lock (cargo update, commit it);
# crates from crates.io need no extra hash here because cargoLock.lockFile pins them by checksum.
{ rustPlatform, lib, pkg-config, sqlite }:

rustPlatform.buildRustPackage {
  pname = "hobnix";
  version = "0.1.0";

  src = lib.cleanSourceWith {
    src = ../rust;
    filter = path: type: baseNameOf path != "target";
  };
  cargoLock.lockFile = ../rust/Cargo.lock;

  # the SQLite of the system (rusqlite without `bundled`): the one python links, so both writers of state.db use the same library
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ sqlite ];

  # cargo test of the workspace runs in the check phase. Not the one test of the linked SQLite: a server whose nixpkgs has an older one must
  # still build (the writer refuses it at runtime). The CI job `rust` runs that test against the SQLite of the pin.
  checkFlags = [ "--skip=the_linked_sqlite_has_the_wal_reset_fix" ];
  # The one file outside rust/ that a test reads: the generated role table, against the roles the operations declare (ADR 0036 OP13). It goes
  # where the test looks for it, beside the source. As an input of the derivation, a changed table runs the test again.
  preCheck = ''
    install -D -m644 ${../scripts/lib/sys-roles.tsv} ../scripts/lib/sys-roles.tsv
  '';
  meta.mainProgram = "hobnix";
}
