#!/usr/bin/python3 -IS
"""Restricted snbk adapter, also installed as a standalone Polkit helper."""
import csv
import io
import json
import os
from pathlib import Path
import re
import shlex
import tempfile
import subprocess
import sys

PROGRAM = next((p for p in ("/usr/bin/snbk", "/usr/sbin/snbk") if os.access(p, os.X_OK)), None)
CONFIGS = Path("/etc/snapper/backup-configs")
# snapper 0.13.1 and later: keeps the highest snapshot number after a restore
SYNC = next((p for p in ("/usr/bin/snapper-sync", "/usr/sbin/snapper-sync") if os.access(p, os.X_OK)), None)
SOURCE = {"", "read-only", "read-write"}
TARGET = {"", "valid", "invalid", "legacy"}


def parse_table(text):
    """Use column names, never assume that the first number is a snapshot ID."""
    lines = csv.reader(io.StringIO(text))
    header = next(lines, None)
    if not header:
        return []
    def key(value):
        return re.sub("[ _-]", "", value.lower())
    header = list(map(key, header))
    def column(*names):
        for name in names:
            if name in header:
                return header.index(name)
        raise ValueError(f"Unknown snbk columns: {header}")
    number = column("number", "num", "#", "id", "snapshot", "snapshotnumber")
    date = column("date", "datetime", "time")
    source = column("sourcestate", "sourcestatus", "source")
    target = column("targetstate", "targetstatus", "target")
    rows = []
    seen = set()
    for fields in lines:
        if not fields:
            continue
        if len(fields) != len(header):
            raise ValueError("Invalid snbk record")
        n = int(fields[number])
        a, b = [v.strip().lower().replace("_", "-").replace(" ", "-")
                for v in (fields[source], fields[target])]
        if n <= 0 or n in seen or a not in SOURCE or b not in TARGET or not (a or b):
            raise ValueError(f"Unknown snapshot state: {fields}")
        seen.add(n)
        rows.append([n, fields[date], a, b])
    return sorted(rows, reverse=True)


SNAPPER_CONFIGS = Path("/etc/snapper/configs")
SSH = {"ssh-host", "ssh-port", "ssh-user", "ssh-identity"}
FIELDS = SSH | {"config", "source-path", "target-mode", "target-path", "automatic", "send-compressed-data"}


def sources():
    result = {}
    if not SNAPPER_CONFIGS.is_dir():
        return result
    for path in sorted(SNAPPER_CONFIGS.iterdir()):
        if path.is_symlink() or not path.is_file() or not re.fullmatch(r"[\w][\w.-]*", path.name):
            continue
        values = {}
        for line in path.read_text().splitlines():
            key, _, value = line.partition("=")
            if key.strip() in ("SUBVOLUME", "FSTYPE"):
                parts = shlex.split(value, comments=True)
                if len(parts) == 1:
                    values[key.strip()] = parts[0]
        if values.get("FSTYPE") == "btrfs" and values.get("SUBVOLUME", "").startswith("/"):
            result[path.name] = values["SUBVOLUME"]
    return result


def endpoint(cfg):
    remote = cfg.get("target-mode") == "ssh-push"
    return (cfg.get("ssh-host", "").lower() if remote else "",
            int(cfg.get("ssh-port") or 22) if remote else 0,
            os.path.normpath(cfg["target-path"]))


def validate(name, fields, origins, configs, editing):
    if not re.fullmatch(r"[\w][\w.-]{0,99}", name):
        raise ValueError("Invalid name")
    if not editing and name in configs:
        raise ValueError("Name already exists")
    if not isinstance(fields, dict) or set(fields) - FIELDS:
        raise ValueError("Invalid settings")
    cfg = fields.copy()
    if cfg.get("config") not in origins:
        raise ValueError("Unknown Snapper configuration")
    cfg["source-path"] = origins[cfg["config"]]
    for key in ("automatic", "send-compressed-data"):
        if type(cfg.get(key)) is not bool:
            raise ValueError("Invalid switch")
    mode = cfg.get("target-mode")
    if mode == "local":
        for key in SSH:
            cfg.pop(key, None)
    elif mode == "ssh-push":
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", cfg.get("ssh-host", "")):
            raise ValueError("Invalid SSH host")
        if "ssh-user" in cfg and not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*", cfg["ssh-user"]):
            raise ValueError("Invalid SSH user")
        port = cfg.get("ssh-port", 22)
        if type(port) is not int or not 1 <= port <= 65535:
            raise ValueError("Invalid SSH port")
    else:
        raise ValueError("Invalid mode")
    for path in [cfg.get("target-path", ""), cfg.get("ssh-identity", "/unused")]:
        if (not path.startswith("/") or path.startswith("//") or ".." in Path(path).parts
                or not path.isprintable() or path == "/"):
            raise ValueError("Invalid absolute path")
    target = os.path.normpath(cfg["target-path"])
    cfg["target-path"] = target
    if mode == "local" and (target == cfg["source-path"] or ".snapshots" in Path(target).parts):
        raise ValueError("Choose a separate backup destination")
    if any(endpoint(other) == endpoint(cfg) for key, other in configs.items() if not editing or key != name):
        raise ValueError("Destination already in use")
    return cfg


def read_configs():
    if CONFIGS.is_symlink():
        raise ValueError("Invalid configuration directory")
    if not CONFIGS.exists():
        return {}
    configs = {}
    for p in sorted(CONFIGS.glob("*.json")):
        if p.is_symlink() or not p.is_file() or p.stem.startswith("-"):
            continue
        # Name the damaged file: otherwise no configuration could be shown
        try:
            cfg = json.loads(p.read_text())
        except (ValueError, UnicodeDecodeError) as exc:
            raise ValueError(f"{p}: {exc}") from None
        if not isinstance(cfg, dict):
            raise ValueError(f"{p}: not a JSON object")
        configs[p.stem] = cfg
    return configs


def write_config(name, cfg, create):
    CONFIGS.mkdir(mode=0o755, exist_ok=True)
    path = CONFIGS / (name + ".json")
    with tempfile.NamedTemporaryFile(mode="w", dir=CONFIGS, delete=False) as tmp:
        temp = Path(tmp.name)
        try:
            json.dump(cfg, tmp, indent=4, ensure_ascii=False)
            tmp.write("\n")
            tmp.flush()
            os.fsync(tmp.fileno())
            if create:
                os.link(temp, path)
            else:
                os.replace(temp, path)
        finally:
            temp.unlink(missing_ok=True)


def execute(*args):
    if not PROGRAM:
        raise FileNotFoundError("snbk")
    proc = subprocess.run([PROGRAM, *args], stdin=subprocess.DEVNULL, capture_output=True,
                          text=True, errors="replace", env={"PATH": "/usr/sbin:/usr/bin",
                          "LC_ALL": "C", "HOME": "/root"})
    if proc.returncode:
        raise RuntimeError((proc.stderr or proc.stdout).strip()[-2000:] or f"snbk ({proc.returncode})")
    return proc.stdout


def obsolete(row):
    return not row[2] and bool(row[3])


def allowed(row, restore):
    _, _, src, dst = row
    ops = []
    if src == "read-only" and dst != "valid":
        ops.append("transfer")
    if restore and not src and dst in ("valid", "legacy"):
        ops.append("restore")
    if dst:
        ops.append("delete")
    return ops


def read_journal():
    # Keep both the selectors and the fields fixed for the privileged helper.
    proc = subprocess.run([
        "/usr/bin/journalctl", "--system", "--no-pager", "--reverse", "--lines=200",
        "--output=json", "--output-fields=MESSAGE,PRIORITY,_COMM",
        "_SYSTEMD_UNIT=snapper-backup.service", "+", "_PID=1", "UNIT=snapper-backup.service",
        "+", "_EXE=/usr/bin/snbk", "+", "_EXE=/usr/sbin/snbk",
    ], stdin=subprocess.DEVNULL, capture_output=True, timeout=10,
        encoding="utf-8", errors="replace", env={"LC_ALL": "C", "PATH": "/usr/bin:/usr/sbin"})
    if proc.returncode:
        raise RuntimeError(proc.stderr.strip()[:500] or "journalctl")
    entries = []
    for line in proc.stdout.split("\n"):
        if not line:
            continue
        entry = json.loads(line)
        message = entry.get("MESSAGE")
        if isinstance(message, list) and all(type(v) is int and 0 <= v <= 255 for v in message):
            message = bytes(message).decode("utf-8", "replace")
        if not isinstance(message, str) or not message.strip():
            continue
        stamp = int(entry["__REALTIME_TIMESTAMP"]) // 1000000
        source = entry.get("_COMM") or "snapper-backup.service"
        entries.append([stamp, source, message.replace("\x00", "�").strip(), entry.get("PRIORITY")])
    return entries


# The systemd units snapper-backup ships:
# - snapper-backup.timer runs the backups marked as automatic;
# - snapper-sync.service (snapper 0.13.1 and later) runs snapper-sync at boot,
#   before snapper's own timers create snapshots. It only needs enabling.
SERVICES = {"snapper-backup.timer": ["--now"], "snapper-sync.service": []}


def unit_state(unit):
    """None if the unit is not installed; otherwise whether it is enabled
    (starts with the system) and active (running or scheduled now)."""
    def ask(verb):
        return subprocess.run(["systemctl", verb, unit], capture_output=True, text=True).stdout.strip()
    enabled = ask("is-enabled")
    if enabled in ("", "not-found"):
        return None
    return {"enabled": enabled == "enabled", "active": ask("is-active") == "active"}


def services():
    return {unit: unit_state(unit) for unit in SERVICES}


def set_service(unit, on):
    if unit not in SERVICES or type(on) is not bool:
        raise ValueError("Unexpected service request")
    proc = subprocess.run(["systemctl", "enable" if on else "disable", *SERVICES[unit], unit],
                          capture_output=True, text=True)
    if proc.returncode:
        raise RuntimeError(proc.stderr.strip()[-2000:] or f"systemctl ({proc.returncode})")
    return True


class Session:
    def __init__(self):
        self.configs = {}
        self.restore = False

    def request(self, op, name="", number=None):
        if op == "journal":
            if name or number is not None:
                raise ValueError("Unexpected journal arguments")
            return read_journal()
        if op == "supports-prune":
            return True
        if op == "configs":
            self.configs = read_configs()
            # snbk 0.13.1 and later list it as "\tsnbk restore [numbers]"
            self.restore = bool(re.search(r"(?m)^\s*snbk\s+restore\b", execute("--help")))
            public = {key: {k: v for k, v in cfg.items() if k in FIELDS}
                      for key, cfg in self.configs.items()}
            return [public, self.restore, services(), SYNC is not None]
        if op == "sources":
            return sources()
        if op == "snapper-sync":
            if name or number is not None or not SYNC:
                raise ValueError("Unexpected snapper-sync request")
            proc = subprocess.run([SYNC], capture_output=True, text=True)
            if proc.returncode:
                raise RuntimeError((proc.stderr or proc.stdout).strip()[-2000:] or f"snapper-sync ({proc.returncode})")
            return proc.stdout.strip()
        if op == "set-service":
            return set_service(name, number)
        current = read_configs()
        if op == "create":
            cfg = validate(name, number, sources(), current, False)
            write_config(name, cfg, True)
            return True
        if name not in self.configs or current.get(name) != self.configs[name]:
            raise ValueError("Reload backup configurations")
        if op == "remove-config":
            (CONFIGS / (name + ".json")).unlink()
            return True
        if op == "edit":
            cfg = validate(name, number, sources(), current, True)
            extra = {k: v for k, v in current[name].items() if k not in FIELDS}
            write_config(name, {**extra, **cfg}, False)
            return True
        if op not in ("list", "transfer", "delete", "restore", "prune"):
            raise ValueError("Unsupported operation")
        rows = parse_table(execute("--csvout", "-b", name, "list"))
        if op == "list":
            return rows
        if op == "prune":
            # Never run an unnumbered delete: new candidates were not approved.
            if (not isinstance(number, list) or len(number) != 4 or type(number[0]) is not int
                    or number not in rows or not obsolete(number)):
                raise ValueError("Backup changed. Refresh and review the selection.")
            execute("-b", name, "delete", str(number[0]))
            return True
        if op == "transfer" and number is None:
            execute("-b", name, "transfer")
        else:
            if type(number) is not int or not any(
                row[0] == number and op in allowed(row, self.restore) for row in rows
            ):
                raise ValueError("Reload snapshot list")
            execute("-b", name, op, str(number))
        return True


def serve():
    session = Session()
    for line in sys.stdin:
        try:
            result = {"data": session.request(*json.loads(line))}
        except Exception as exc:
            result = {"error": str(exc)}
        print(json.dumps(result), flush=True)


if __name__ == "__main__":
    if os.geteuid() != 0:
        sys.exit(1)
    serve()
