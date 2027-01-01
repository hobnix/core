# The Rust part of the core (rust/, docs/adr/0001-rust-strangler.md): the `hobnix` program that registry rows named rust:<subcommand> run.
# Locked dependencies, built offline. After changing a dependency in rust/Cargo.toml refresh rust/Cargo.lock (cargo update, commit it);
# crates from crates.io need no extra hash here because cargoLock.lockFile pins them by checksum.
{ rustPlatform, lib, pkg-config, sqlite, util-linux, git, openssh }:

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
  # flock, which the lock libraries run in tests/locks_with_bash.rs; git, whose reads the tests of the Git adapter run against repositories they make;
  # openssh, whose ssh-keygen makes and checks the signed tags of those tests
  nativeCheckInputs = [ util-linux git openssh ];

  # cargo test of the workspace runs in the check phase. Not the one test of the linked SQLite: a server whose nixpkgs has an older one must
  # still build (the writer refuses it at runtime). The CI job `rust` runs that test against the SQLite of the pin.
  checkFlags = [ "--skip=the_linked_sqlite_has_the_wal_reset_fix" ];
  # The files outside rust/ that tests read go where the tests look for them, beside the source. As inputs of the derivation, a changed
  # file runs the tests again:
  # - the generated role table, against the roles the operations declare (ADR 0036 OP13);
  # - the lock libraries that tests/locks_with_bash.rs runs in bash (ADR 0038 JR6, JR11): ilock.sh, bulklock.sh, and what they source in
  #   turn: incus-targets.sh, ui.sh, i18n.sh, setting.sh and refuse-code.sh;
  # - api-level and the error catalogue, against the contract types of hobnix-core (ADR 0039 rule 17);
  # - the job.* rows of tests/fixtures/job-events.tsv, which the shell test tests/job-events-shape.sh reads too (#1565);
  # - the unit rules scripts/lib/unit-topics.tsv and the cases tests/fixtures/unit-watch.tsv, which tests/unit-watch.sh reads too, and
  #   scripts/unit-watch.py, whose bus match the Rust watcher must equal (#1341);
  # - scripts/state-db.py, which the tests of the live store or the live topics read (#1341);
  # - scripts/lib/live-topics.tsv, which the tests of the live store or the live topics read (#1341);
  # - the sign-in vectors and the shared session file of tests/fixtures/web-signin, which the Python tests read too (#1430).
  preCheck = ''
    install -D -m644 ${../scripts/lib/sys-roles.tsv} ../scripts/lib/sys-roles.tsv
    install -D -m644 ${../scripts/lib/api-level} ../scripts/lib/api-level
    install -D -m644 ${../scripts/lib/error-codes.tsv} ../scripts/lib/error-codes.tsv
    install -D -m644 ${../scripts/lib/ilock.sh} ../scripts/lib/ilock.sh
    install -D -m644 ${../scripts/lib/bulklock.sh} ../scripts/lib/bulklock.sh
    install -D -m644 ${../scripts/lib/incus-targets.sh} ../scripts/lib/incus-targets.sh
    install -D -m644 ${../scripts/lib/ui.sh} ../scripts/lib/ui.sh
    install -D -m644 ${../scripts/lib/i18n.sh} ../scripts/lib/i18n.sh
    install -D -m644 ${../scripts/lib/setting.sh} ../scripts/lib/setting.sh
    install -D -m644 ${../scripts/lib/refuse-code.sh} ../scripts/lib/refuse-code.sh
    install -D -m644 ${../scripts/lib/event-topics.tsv} ../scripts/lib/event-topics.tsv
    install -D -m644 ${../tests/fixtures/job-events.tsv} ../tests/fixtures/job-events.tsv
    install -D -m644 ${../scripts/lib/unit-topics.tsv} ../scripts/lib/unit-topics.tsv
    install -D -m644 ${../tests/fixtures/unit-watch.tsv} ../tests/fixtures/unit-watch.tsv
    install -D -m644 ${../scripts/unit-watch.py} ../scripts/unit-watch.py
    install -D -m644 ${../tests/fixtures/web-signin/vectors.json} ../tests/fixtures/web-signin/vectors.json
    install -D -m644 ${../tests/fixtures/web-signin/sessions.json} ../tests/fixtures/web-signin/sessions.json
    install -D -m644 ${../tests/fixtures/web-features/cases.json} ../tests/fixtures/web-features/cases.json
    install -D -m644 ${../scripts/state-db.py} ../scripts/state-db.py
    install -D -m644 ${../scripts/lib/live-topics.tsv} ../scripts/lib/live-topics.tsv
  '';
  meta.mainProgram = "hobnix";
}
