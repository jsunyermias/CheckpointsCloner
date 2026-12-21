import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import backend


def setUpModule():
    # Never ask the host's systemd from the tests
    units = patch.object(backend, "services", return_value={})
    units.start()
    unittest.addModuleCleanup(units.stop)

SERVICES = backend.services

CSV = '''number,date,source-state,target-state
1,2026-01-10 01:15:00,read-only,
2,2026-01-11 01:15:00,,valid
3,2026-01-12 01:15:00,read-write,
'''



# Excerpt of `snbk --help` from snapper 0.13.2
RESTORE_0_13_2 = """  Restore:
\tsnbk restore [numbers]

"""
HELP_0_13_2 = """usage: snbk [--global-options] <command> [command-arguments]

  List:
\tsnbk list

  Transfer:
\tsnbk transfer [numbers]

  Delete:
\tsnbk delete [numbers]

""" + RESTORE_0_13_2 + """  Transfer and delete:
\tsnbk transfer-and-delete

    Notes:
\t- Restart the `snapperd` service to make the restored snapshots visible immediately.
"""

class ClonerTests(unittest.TestCase):
    def test_csv(self):
        rows = backend.parse_table(CSV)
        self.assertEqual([r[0] for r in rows], [3, 2, 1])
        self.assertEqual(backend.allowed(rows[0], True), [])
        self.assertEqual(backend.allowed(rows[1], False), ["delete"])
        self.assertEqual(backend.allowed(rows[1], True), ["restore", "delete"])
        self.assertEqual(backend.allowed(rows[2], False), ["transfer"])

    def test_invalid_csv(self):
        for bad in ["Other\n", CSV.replace("valid", "other"), CSV+CSV.splitlines()[1], CSV+"4,short"]:
            with self.assertRaises(ValueError):
                backend.parse_table(bad)

    def test_restore_is_detected_from_the_real_help(self):
        # snbk 0.13.0 has no restore; its other commands must not count
        for help_text, expected in ((HELP_0_13_2, True), (HELP_0_13_2.replace(RESTORE_0_13_2, ""), False)):
            with patch.object(backend, "read_configs", return_value={}), \
                    patch.object(backend, "execute", return_value=help_text):
                self.assertEqual(backend.Session().request("configs")[1], expected)

    def test_snapper_sync(self):
        session = backend.Session()
        with patch.object(backend, "SYNC", None):
            self.assertRaises(ValueError, session.request, "snapper-sync")
        with patch.object(backend, "SYNC", "/usr/bin/snapper-sync"), patch.object(backend.subprocess, "run") as run:
            run.return_value = type("P", (), {"returncode": 0, "stdout": "/srv/lab/.snapshots/5 created.\n", "stderr": ""})()
            self.assertEqual(session.request("snapper-sync"), "/srv/lab/.snapshots/5 created.")
            run.assert_called_with(["/usr/bin/snapper-sync"], capture_output=True, text=True)
            # It takes no arguments: nothing from the application reaches it
            for bad in [("snapper-sync", "lab"), ("snapper-sync", "", 5)]:
                self.assertRaises(ValueError, session.request, *bad)
            run.return_value = type("P", (), {"returncode": 1, "stdout": "", "stderr": "Error: 'jq' is required"})()
            self.assertRaisesRegex(RuntimeError, "jq", session.request, "snapper-sync")

    def test_services(self):
        def systemctl(answers):
            return lambda argv, **_: type("P", (), {"stdout": answers.get(argv[1], "") + "\n",
                                                   "returncode": 0, "stderr": ""})()
        with patch.object(backend, "services", new=SERVICES), patch.object(backend.subprocess, "run") as run:
            run.side_effect = systemctl({"is-enabled": "disabled", "is-active": "inactive"})
            self.assertEqual(backend.unit_state("snapper-backup.timer"), {"enabled": False, "active": False})
            run.side_effect = systemctl({"is-enabled": "enabled", "is-active": "active"})
            self.assertEqual(backend.services(), {"snapper-backup.timer": {"enabled": True, "active": True},
                                                  "snapper-sync.service": {"enabled": True, "active": True}})
            # Not installed (snapper-sync.service comes with snapper 0.13.1): nothing to offer
            run.side_effect = systemctl({"is-enabled": "not-found"})
            self.assertIsNone(backend.unit_state("snapper-sync.service"))
        with patch.object(backend.subprocess, "run") as run:
            run.return_value.returncode = 0
            session = backend.Session()
            self.assertTrue(session.request("set-service", "snapper-backup.timer", True))
            run.assert_called_with(["systemctl", "enable", "--now", "snapper-backup.timer"],
                                   capture_output=True, text=True)
            session.request("set-service", "snapper-backup.timer", False)
            run.assert_called_with(["systemctl", "disable", "--now", "snapper-backup.timer"],
                                   capture_output=True, text=True)
            # The boot service is only enabled: it runs at the next boot
            session.request("set-service", "snapper-sync.service", True)
            run.assert_called_with(["systemctl", "enable", "snapper-sync.service"], capture_output=True, text=True)
            for bad in [("set-service", "snapper-backup.timer", "yes"), ("set-service", "sshd.service", True),
                        ("set-service", "", True), ("set-service", "snapper-sync.service", None)]:
                self.assertRaises(ValueError, session.request, *bad)

    def test_session(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(backend, "CONFIGS", Path(tmp)), \
                patch.object(backend, "execute") as run:
            config = Path(tmp)/"home.json"
            config.write_text(json.dumps({"config":"home", "target-mode":"local", "target-path":"/backup"}))
            run.side_effect = lambda *a: HELP_0_13_2 if a == ("--help",) else CSV
            session = backend.Session()
            configs, restore, units, _ = session.request("configs")
            self.assertEqual(units, {})
            self.assertTrue(restore)
            self.assertIn("home", configs)
            for op, name, n in [("delete", "home", None), ("delete", "home", True),
                                ("transfer", "home", 3), ("transfer", "other", 1),
                                ("restore", "home", 1), ("delete", "home", "2"),
                                ("transfer-and-delete", "home", None)]:
                with self.assertRaises(ValueError):
                    session.request(op, name, n)
            self.assertTrue(all(c.args[0] in ("--help", "--csvout") for c in run.call_args_list))
            session.request("transfer", "home", 1)
            run.assert_called_with("-b", "home", "transfer", "1")
            session.request("transfer", "home")
            run.assert_called_with("-b", "home", "transfer")
            session.request("restore", "home", 2)
            run.assert_called_with("-b", "home", "restore", "2")
            session.request("delete", "home", 2)
            run.assert_called_with("-b", "home", "delete", "2")
            config.write_text('{"target-path":"/different"}')
            with self.assertRaises(ValueError):
                session.request("delete", "home", 2)


class ConfigurationTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        sources = self.root / "sources"
        sources.mkdir()
        (sources / "home").write_text('SUBVOLUME="/home"\nFSTYPE="btrfs"\n')
        (sources / "other").write_text('SUBVOLUME="/srv"\nFSTYPE="lvm(ext4)"\n')
        self.dest = self.root / "saved"
        for key, value in [("SNAPPER_CONFIGS", sources), ("CONFIGS", self.dest)]:
            p = patch.object(backend, key, value)
            p.start()
            self.addCleanup(p.stop)
        self.session = backend.Session()
        self.values = {"config":"home", "source-path":"/untrusted", "target-mode":"local",
                       "target-path":"/backup", "automatic":False, "send-compressed-data":True}

    def reload(self):
        with patch.object(backend, "execute", return_value=""):
            return self.session.request("configs")[0]

    def test_damaged_files_are_named(self):
        self.dest.mkdir()
        (self.dest / "broken.json").write_text("{")
        with self.assertRaisesRegex(ValueError, "broken.json"):
            self.reload()
        (self.dest / "broken.json").write_text("[]")
        with self.assertRaisesRegex(ValueError, "broken.json: not a JSON object"):
            self.reload()

    def test_without_snapper_configs(self):
        with patch.object(backend, "SNAPPER_CONFIGS", self.root / "missing"):
            self.assertEqual(self.session.request("sources"), {})

    def test_create_edit_remove(self):
        self.assertEqual(self.session.request("sources"), {"home":"/home"})
        self.session.request("create", "local", self.values)
        path = self.dest / "local.json"
        cfg = json.loads(path.read_text())
        self.assertEqual(cfg["source-path"], "/home")
        cfg["custom"] = "preserved"
        path.write_text(json.dumps(cfg))
        self.reload()
        remote = dict(self.values, **{"target-mode":"ssh-push", "ssh-host":"test.example",
                                       "ssh-port":2222, "ssh-identity":"/root/.ssh/key"})
        self.session.request("edit", "local", remote)
        self.assertEqual(self.reload()["local"]["ssh-port"], 2222)
        self.session.request("edit", "local", self.values)
        self.assertNotIn("ssh-host", self.reload()["local"])
        self.assertEqual(json.loads(path.read_text())["custom"], "preserved")
        backup = self.root / "backup"
        backup.write_text("unchanged")
        self.session.request("remove-config", "local")
        self.assertFalse(path.exists())
        self.assertEqual(backup.read_text(), "unchanged")

    def test_reject_invalid_or_stale(self):
        for name, changes in [("../unsafe", {}), ("bad", {"target-path":"rel"}),
                              ("unknown", {"config":"other"}), ("extra", {"target-btrfs-bin":"/bin/sh"}),
                              ("remote", {"target-mode":"ssh-push", "ssh-host":"-x"}),
                              ("bad", {"target-path":"/home"})]:
            with self.assertRaises(ValueError):
                self.session.request("create", name, self.values | changes)
        self.session.request("create", "local", self.values)
        self.reload()
        with self.assertRaises(ValueError):
            self.session.request("create", "copy", self.values)
        with self.assertRaises(ValueError):
            self.session.request("create", "local", self.values | {"target-path":"/new"})
        path = self.dest / "local.json"
        path.write_text(json.dumps(self.values | {"target-path":"/changed"}))
        for op in ("edit", "remove-config"):
            with self.assertRaises(ValueError):
                self.session.request(op, "local", self.values)

    def test_prune_revalidates_approved_row(self):
        self.session.request("create", "local", self.values)
        self.reload()
        row = backend.parse_table(CSV)[1]
        for table in (CSV.replace(",,valid", ",read-only,valid"),
                      CSV.replace("2026", "2027"), CSV.replace(",,valid", ",,invalid")):
            with patch.object(backend, "execute", return_value=table) as run:
                with self.assertRaises(ValueError):
                    self.session.request("prune", "local", row)
                run.assert_called_once_with("--csvout", "-b", "local", "list")
        with patch.object(backend, "execute", return_value=CSV+"4,another,,valid\n") as run:
            self.session.request("prune", "local", row)
            run.assert_called_with("-b", "local", "delete", "2")
            self.assertEqual(run.call_count, 2)


class JournalTests(unittest.TestCase):
    @patch("backend.subprocess.run")
    def test_journal_scoped(self, run):
        run.return_value.returncode = 0
        run.return_value.stdout = "\n".join(json.dumps(entry) for entry in [
            {"__REALTIME_TIMESTAMP":"1700000000123456", "_COMM":"snbk", "MESSAGE":"<3> backup", "PRIORITY":"3"},
            {"__REALTIME_TIMESTAMP":"1600000000000000", "_COMM":"systemd", "MESSAGE":[79,75]},
            {"MESSAGE":None}])
        session = backend.Session()
        self.assertEqual(session.request("journal"), [[1700000000,"snbk","<3> backup","3"],
                                                      [1600000000,"systemd","OK",None]])
        args = run.call_args.args[0]
        self.assertIn("_SYSTEMD_UNIT=snapper-backup.service", args)
        self.assertIn("--lines=200", args)
        with self.assertRaises(ValueError):
            session.request("journal", "other.service")
        run.assert_called_once()

    @patch("backend.subprocess.run")
    def test_journal_denied(self, run):
        run.return_value.returncode = 1
        run.return_value.stderr = "insufficient permissions"
        with self.assertRaisesRegex(RuntimeError, "insufficient permissions"):
            backend.read_journal()
