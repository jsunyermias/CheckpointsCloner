#!/bin/bash
# Fedora x86_64. Isolated guest, no network, no host filesystems mounted.
set -euo pipefail
src=$(cd "$(dirname "$0")/.." && pwd)
kernel=${KERNEL:-$(ls /usr/lib/modules/*/vmlinuz | sort -V | tail -1)}
test -r "$kernel"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir -p root/{usr/bin,dev,etc/{systemd/system,snapper/{configs,backup-configs},sysconfig},proc,sys,tmp,mnt,run,root,var/{log,lib},backup}
ln -s usr/bin root/bin
ln -s usr/bin root/sbin
ln -s bin root/usr/sbin
for cmd in bash cp mount mkfs.btrfs btrfs findmnt blkid realpath mkdir rm rmdir cat sleep grep ln snapper snbk python3 journalctl systemctl /usr/lib/systemd/{systemd,systemd-journald,systemd-executor}; do
    f=$(type -P "$cmd")
    if [[ $cmd = /* ]]; then cp -L --parents "$cmd" root; else cp -L "$f" "root/usr/bin/$cmd"; fi
    ldd "$f" | awk '/=> \// {print $3} /^\s*\// {print $1}' >>libs
done
for f in /usr/lib64/{libbpf.so.1,libkmod.so.2,libseccomp.so.2,libmount.so.1,libcap.so.2,libblkid.so.1}; do
    echo "$f" >>libs
    ldd "$f" | awk '/=> \// {print $3}' >>libs
done
mkdir -p root/{usr/lib/systemd/system,etc/systemd/system.conf.d,var/tmp,usr/local/bin,usr/local/sbin,sys/fs/cgroup}
ln -s /proc/self/mounts root/etc/mtab
sort -u libs | xargs cp -L --parents -t root
ln -s bash root/usr/bin/sh
ln -s /usr/lib/systemd/systemd root/init
cp -L --parents /usr/lib/os-release /usr/share/snapper/config-templates/default root
ln -s ../usr/lib/os-release root/etc/os-release
py=$(python3 -IS -c 'import os;print(os.path.dirname(os.__file__))')
cp --parents -r "$py"/*.py "$py"/{encodings,json,collections,re,lib-dynload,pathlib,compression} root
cp "$src/backend.py" root/
echo 'root:x:0:0:root:/root:/bin/bash' >root/etc/passwd
printf 'root:x:0:\nsystemd-journal:x:190:\n' >root/etc/group
echo 123456789012345678901234567890ab >root/etc/machine-id
echo 'SNAPPER_CONFIGS="lab"' >root/etc/sysconfig/snapper
printf 'SUBVOLUME="/mnt/lab"\nFSTYPE="btrfs"\n' >root/etc/snapper/configs/lab
echo '{"config":"lab","source-path":"/mnt/lab","target-mode":"local","target-path":"/backup","automatic":true}' >root/etc/snapper/backup-configs/lab.json
units=root/etc/systemd/system
cp /usr/lib/systemd/system/systemd-journald.socket "$units/"
cat >"$units/systemd-journald.service" <<'EOF'
[Unit]
DefaultDependencies=no
Requires=systemd-journald.socket
After=systemd-journald.socket
[Service]
Type=notify
FileDescriptorStoreMax=128
ExecStart=/usr/lib/systemd/systemd-journald
StandardOutput=null
EOF
cat >"$units/snapper-backup.service" <<'EOF'
[Unit]
DefaultDependencies=no
After=systemd-journald.service
[Service]
Type=oneshot
Environment=LC_ALL=C
StandardOutput=journal
StandardError=journal
ExecStart=/usr/bin/snbk --no-dbus --verbose --automatic transfer-and-delete
EOF
cat >"$units/test.service" <<'EOF'
[Unit]
DefaultDependencies=no
Requires=systemd-journald.service
After=systemd-journald.service
[Service]
StandardOutput=tty
StandardError=tty
TTYPath=/dev/console
ExecStart=/bin/bash /test
EOF
cat >root/test <<'EOF'
export LC_ALL=C
set -eu
trap 'echo "VM EXIT $?"; echo o >/proc/sysrq-trigger; sleep 60' EXIT
echo START_VM
mkfs.btrfs -q -f /dev/vda
mkfs.btrfs -q -f /dev/vdb
mount /dev/vda /mnt
mount /dev/vdb /backup
btrfs subvolume create /mnt/lab
btrfs subvolume create /mnt/lab/.snapshots
echo checkpoint >/mnt/lab/test.txt
snapper --no-dbus -c lab create -d first
run_backup() {
    systemctl start snapper-backup.service || {
        journalctl --no-pager -u snapper-backup.service
        exit 1
    }
}
run_backup
grep -qx checkpoint /backup/1/snapshot/test.txt
echo manual >/mnt/lab/test.txt
snapper --no-dbus -c lab create -d manual
snbk --no-dbus -b lab transfer 2
grep -qx manual /backup/2/snapshot/test.txt
echo latest >/mnt/lab/test.txt
snapper --no-dbus -c lab create -d latest
snapper --no-dbus -c lab delete 1
run_backup
test ! -e /backup/1
grep -qx latest /backup/3/snapshot/test.txt
snbk --no-dbus --csvout -b lab list >/tmp/list
cat /tmp/list
python3 -BS - <<'CHECK'
import backend
rows = backend.parse_table(open("/tmp/list").read())
assert [(n,src,dst) for n,_,src,dst in rows] == [(3,"read-only","valid"),(2,"read-only","valid")], rows
CHECK
# New process, as when reopening the application. Exercise the exact helper protocol.
echo '["journal"]' | python3 -IS /backend.py >/tmp/reply
python3 -BS - <<'CHECK'
import json
reply = json.load(open("/tmp/reply"))
events = reply["data"]
for event in reversed(events):
    print(event)
messages = [msg for _,src,msg,_ in events if src == "snbk"]
assert any("Transferring snapshot 1" in msg for msg in messages)
assert any("Transferring snapshot 3" in msg for msg in messages)
print("MANUAL_TRANSFER_LOGGED", any("Transferring snapshot 2" in msg for msg in messages))
CHECK
echo CLONER_TEST_OK
EOF
(cd root && find . -print0 | cpio --quiet --null -o -H newc --owner=0:0) >initrd
truncate -s 512M src.img dest.img
timeout 90 qemu-system-x86_64 -accel tcg -cpu max -m 1280 -nic none -no-reboot -display none -serial stdio \
    -kernel "$kernel" -initrd initrd -append 'console=ttyS0 quiet panic=1 rdinit=/init systemd.unit=test.service systemd.show_status=false systemd.log_target=console systemd.log_level=info systemd.crash_action=reboot' \
    -drive file=src.img,format=raw,if=virtio -drive file=dest.img,format=raw,if=virtio | tee log
grep -q '^CLONER_TEST_OK' log
grep -q '^VM EXIT 0' log
