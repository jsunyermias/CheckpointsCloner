# Checkpoints Cloner

A GNOME-style graphical interface for Snapper backups made with snbk, written
in Rust with GTK 4 and libadwaita. It exposes what snbk and snapper-backup
already provide. It does not install its own timers or change the Snapper
source configurations.

[![Checkpoints Cloner — Local and SSH backup points](docs/overview.png)](docs/SCREENSHOTS.md)

[Browse all 36 screenshots by task](docs/SCREENSHOTS.md)

## Backup view

Each card shows the source, the destination and the state of one backup
configuration. "Back up now" copies only the pending snapshots of that card.
Expand the snapshot list to see the details and open the menu of each backup.
Several lists can stay open at once.

## Backup points

Press **+** to create a point. Choose the Btrfs Snapper configuration; the
application reads its mount point from `/etc/snapper/configs`. Pick a local
folder or type an absolute path on an SSH server. Both the source and the
destination must be on Btrfs, including remote destinations. The SSH key is given by its
path on the source machine.

The card's **⋮** menu edits, duplicates or removes the point. The name
identifies the file and stays fixed when editing. Duplicate opens a form with
another name, an empty destination and automatic backups turned off. Remove
deletes only the configuration file, never the backups or the source.

The automatic backups switch controls snbk's `automatic` option. Those backups
run only while `snapper-backup.timer` is active. The timer is turned on in the
Services panel of the main menu, and a notice offers it when automatic points
exist with the timer off. Use a dedicated destination for each source. The
compression option applies when both systems support it.

## Real backups

The application needs the snbk binary from the snapper-backup package, a Btrfs
Snapper configuration and the Polkit helper. On Fedora, snapper-backup is
available from Fedora 44. See
[Fedora Packages](https://packages.fedoraproject.org/pkgs/snapper/snapper-backup/)
and [the Snapper guide](https://snapper.io/2024/11/11/snbk.html).

Install the helper and policy with the application as described below. Unlocking starts an administrator session that lasts
until the window closes. The helper manages `/etc/snapper/backup-configs/*.json`
and can turn on or off the systemd units shipped with snapper-backup:
`snapper-backup.timer` and, with snapper 0.13.1 or later, `snapper-sync.service`,
which runs `snapper-sync` at boot. Both are in the Services panel. SSH
connections must work without interaction.

Batch copies use `transfer`. The menu of each row copies one snapshot, deletes
its backup at the destination or restores it when snbk offers `restore`.
Restoring recovers a snapshot at the source; it does not roll back or restart
snapperd. After restoring a backup that is not the latest one, use "Synchronize
snapshot numbers…" in the main menu. It runs `snapper-sync` (snapper 0.13.1 or
later), which creates in each source an empty folder with the highest number of
its backups so snapper does not reuse numbers. The item is enabled only when
`snapper-sync` is installed.

## Progress and history

"Back up now" processes the pending numbers shown on the card, from lowest to
highest. Before each transfer the helper checks that the snapshot still exists.
The progress bar counts finished snapshots; it does not estimate bytes or time.
"Stop after this operation" lets the active transfer finish. If one fails, the
batch stops and the card is refreshed.

The history in the main menu separates "This session" from "System journal".
The first keeps manual operations in memory until the application closes. The
second reads, through the helper, the latest 200 available messages from snbk
and snapper-backup.service. Manual operations whose output did not reach the
journal cannot be reconstructed.

Free space belongs to the file system of the local path when the card is
loaded. Refresh to query it again. It does not check that the intended disk is
mounted.

## Actions per point and in groups

The Actions section of each point's ⋮ menu copies pending snapshots, cleans the
destination or synchronizes. With several points, tick the circles in the top
left corner of the cards. The bar next to the filters shows how many points are
selected, the select all and clear buttons and the actions menu. Filtering
clears the selection of hidden points. Points are processed one after another.
The automatic filter changes only the selection; it does not start the timer.

"Clean destination" offers to delete backups whose source snapshot no longer
exists. Review the paths, numbers and dates before confirming. "Synchronize"
first completes every transfer and then cleans. If an operation fails, the
batch stops. Stopping lets the current operation finish and keeps what was done.

To delete only what was confirmed, the helper checks again the number, date and
states of each backup and deletes them one by one. If those details changed,
review the list again. After updating the helper, restart the application.

## Requirements

- Rust 1.92 or newer, GTK 4.14 or newer and libadwaita 1.5 or newer (including
  development headers).
- Python 3 for the privileged helper (`backend.py`), Polkit and systemd.
- snapper-backup (provides snbk).
- GNU Make, a C compiler, pkg-config, Python 3 and GNU Gettext for the build.

## Build, test and install

Run these commands from this repository. Build as a regular user.

```sh
make check
make
sudo make install
snbk-gtk
```

This installs the app, translations, desktop files, helper and Polkit policy.
For removal use `sudo make uninstall` from the same build tree. If you change
the prefix, use the same path settings for build, installation and removal.
For a debug build use `make preview`. To update only its helper and policy,
run `sudo make PROFILE=debug install-permissions` after building the preview.
Restart the application after updating the helper.

## Integration test in a VM

From the project root run `./tools/test-snbk-vm.sh` as a normal user. It targets
Fedora 44 x86_64 with QEMU, cpio, Python 3, systemd, btrfs-progs, Snapper and
snapper-backup installed. It boots with CPU emulation, without network, with
two temporary Btrfs disks, and removes the images at the end. `CLONER_TEST_OK`
and `VM EXIT 0` mean the test passed. It does not start GTK, Polkit or the timer.

## Language support

English is the source language and the only language built into the
application. Other languages use external GNU Gettext catalogs. See
[TRANSLATIONS.md](TRANSLATIONS.md).

## Maintenance

See [architecture and manual testing](docs/ARCHITECTURE.md),
[contribution and release steps](CONTRIBUTING.md) and
[security reporting](SECURITY.md). AI coding agents have written and
maintained this project under human supervision.

## License

GPL-3.0-or-later.
