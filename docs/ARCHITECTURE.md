# Checkpoints Cloner architecture

## Process boundaries

`src/main.rs` initializes GTK, localization and the application ID
`io.github.jsunyermias.CheckpointsCloner`. The desktop process runs as the signed-in user.
`src/related.rs` discovers installed sibling launchers. Opening another app
does not transfer the current authorization session.

The window owns a backend session and an in-memory operation list. The Rust
client exchanges one JSON request and reply per line with the Python helper.

`src/model.rs` interprets snapshot states and prepares batches. `src/batch.rs`
shows the plan and processes transfers before pruning. The helper must recheck
each approved deletion against the current configuration and snapshot state.
The system journal is a separate, incomplete source of historical messages.
Check support for optional commands at runtime. Both endpoints must use Btrfs.

## Installed resources

The Makefile builds the program and prepares its helper, Polkit policy and
catalogs in a single build. Rust reads `LIBEXECDIR` and `LOCALEDIR` at compile
time. The policy template must resolve to the same executable path. The default
prefix is `/usr/local`. Packages use `/usr` and may override the helper directory.
`DESTDIR` stages files without changing those runtime paths.

The gettext domain is `snbk-gtk` in every installation. User catalogs take
precedence over the installed catalogs. The directory containing the checkout
or release archive may have any name.

## Manual verification

Run `tools/test-snbk-vm.sh` for a disposable real backup. Confirm that stopping a batch prevents subsequent deletions.

Test authentication separately on a GNOME desktop with a Polkit agent. Check
cancellation, retry, a second operation in the same window and a fresh launch.

## Structure

- `src/window.rs` manages application state. Its submodules `cards.rs` and
  `batch.rs` handle selection, previews and execution.
- `src/editor.rs` edits backup points. `src/panels.rs` contains history and services.
- `src/client.rs` and `src/json.rs` communicate with `backend.py`.
- `test_backend.py` exercises the helper independently of GTK.
