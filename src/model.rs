//! What the window shows and decides, without widgets: the snapshots of a
//! backup configuration, which operations each one allows, batch plans and the
//! checks of the configuration editor. The helper checks everything again.
use crate::i18n::tr;
use crate::json::Value;
use std::collections::BTreeMap;

pub type Configs = BTreeMap<String, Value>;

/// A snapshot as `snbk list` gives it: number, date, state at the source
/// (“”, read-only, read-write) and at the destination (“”, valid, invalid, legacy).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub number: i64,
    pub date: String,
    pub source: String,
    pub target: String,
}

impl Row {
    pub fn from_value(v: &Value) -> Option<Row> {
        let f = v.list();
        Some(Row {
            number: f.first()?.int()?,
            date: f.get(1)?.str()?.into(),
            source: f.get(2)?.str()?.into(),
            target: f.get(3)?.str()?.into(),
        })
    }
    pub fn to_value(&self) -> Value {
        Value::List(vec![
            self.number.into(),
            self.date.as_str().into(),
            self.source.as_str().into(),
            self.target.as_str().into(),
        ])
    }
}

pub fn rows(v: &Value) -> Vec<Row> {
    v.list().iter().filter_map(Row::from_value).collect()
}

/// Only at the destination: its snapshot no longer exists at the source.
pub fn obsolete(row: &Row) -> bool {
    row.source.is_empty() && !row.target.is_empty()
}

/// The operations of one snapshot, as the helper allows them.
pub fn allowed(row: &Row, restore: bool) -> Vec<&'static str> {
    let mut ops = Vec::new();
    if row.source == "read-only" && row.target != "valid" {
        ops.push("transfer");
    }
    if restore && row.source.is_empty() && (row.target == "valid" || row.target == "legacy") {
        ops.push("restore");
    }
    if !row.target.is_empty() {
        ops.push("delete");
    }
    ops
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Batch {
    Copy,
    Clean,
    Sync,
}

impl Batch {
    pub fn title(self) -> &'static str {
        match self {
            Batch::Copy => tr("Back up now"),
            Batch::Clean => tr("Clean destination"),
            Batch::Sync => tr("Synchronize"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub key: String,
    /// “transfer” or “prune”
    pub op: &'static str,
    pub row: Row,
}

/// What a batch does: first the copies (oldest first), then the deletions.
pub fn plan(snapshots: &[(String, Vec<Row>)], mode: Batch) -> Vec<Job> {
    let mut jobs = Vec::new();
    if matches!(mode, Batch::Copy | Batch::Sync) {
        for (key, rows) in snapshots {
            let mut sorted = rows.clone();
            sorted.sort_by_key(|r| r.number);
            for row in sorted.into_iter().filter(|r| allowed(r, false).contains(&"transfer")) {
                jobs.push(Job { key: key.clone(), op: "transfer", row });
            }
        }
    }
    if matches!(mode, Batch::Clean | Batch::Sync) {
        for (key, rows) in snapshots {
            for row in rows.iter().filter(|r| obsolete(r)) {
                jobs.push(Job { key: key.clone(), op: "prune", row: row.clone() });
            }
        }
    }
    jobs
}

/// The verb of an operation, for menus, confirmations and the history.
pub fn verb(op: &str) -> &'static str {
    match op {
        "transfer" => tr("Transfer"),
        "restore" => tr("Restore"),
        _ => tr("Delete backup"),
    }
}

pub fn remote(cfg: &Value) -> bool {
    cfg.text("target-mode") == "ssh-push"
}

/// Where the backups go: `host:/path` or `/path`.
pub fn destination(cfg: &Value) -> String {
    if remote(cfg) {
        format!("{}:{}", cfg.text("ssh-host"), cfg.text("target-path"))
    } else {
        cfg.text("target-path").into()
    }
}

fn normpath(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

fn endpoint(cfg: &Value) -> (String, i64, String) {
    let port = cfg.get("ssh-port").and_then(Value::int).unwrap_or(22);
    if remote(cfg) {
        (cfg.text("ssh-host").to_lowercase(), port, normpath(cfg.text("target-path")))
    } else {
        (String::new(), 0, normpath(cfg.text("target-path")))
    }
}

fn word(s: &str, first: impl Fn(char) -> bool, rest: impl Fn(char) -> bool) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(first) && chars.all(rest)
}

/// Word characters, as Python's `\w` (letters, digits, underscore).
fn w(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The editor's checks, the same as the helper's. The error is the helper's
/// English text, so `validation_message` can explain it.
pub fn validate(name: &str, fields: &Value, origins: &BTreeMap<String, String>, configs: &Configs, editing: bool) -> Result<Value, &'static str> {
    if !word(name, w, |c| w(c) || c == '.' || c == '-') || name.chars().count() > 100 {
        return Err("Invalid name");
    }
    if !editing && configs.contains_key(name) {
        return Err("Name already exists");
    }
    let Value::Object(mut cfg) = fields.clone() else { return Err("Invalid settings") };
    let Some(source) = cfg.get("config").and_then(Value::str).and_then(|c| origins.get(c)).cloned() else {
        return Err("Unknown Snapper configuration");
    };
    cfg.insert("source-path".into(), source.as_str().into());
    for key in ["automatic", "send-compressed-data"] {
        if cfg.get(key).and_then(Value::bool).is_none() {
            return Err("Invalid switch");
        }
    }
    let ssh = ["ssh-host", "ssh-port", "ssh-user", "ssh-identity"];
    match cfg.get("target-mode").and_then(Value::str) {
        Some("local") => ssh.iter().for_each(|k| {
            cfg.remove(*k);
        }),
        Some("ssh-push") => {
            let alnum = |c: char| c.is_ascii_alphanumeric();
            let host = cfg.get("ssh-host").and_then(Value::str).unwrap_or("");
            if !word(host, alnum, |c| alnum(c) || "_.-".contains(c)) {
                return Err("Invalid SSH host");
            }
            if let Some(user) = cfg.get("ssh-user") {
                let ok = |c: char| alnum(c) || c == '_';
                if !user.str().is_some_and(|u| word(u, ok, |c| ok(c) || ".-".contains(c))) {
                    return Err("Invalid SSH user");
                }
            }
            let port = cfg.get("ssh-port").cloned().unwrap_or(Value::Int(22));
            if !port.int().is_some_and(|p| (1..=65535).contains(&p)) {
                return Err("Invalid SSH port");
            }
        }
        _ => return Err("Invalid mode"),
    }
    let target = cfg.get("target-path").and_then(Value::str).unwrap_or("").to_string();
    let identity = cfg.get("ssh-identity").and_then(Value::str).unwrap_or("/unused").to_string();
    for path in [&target, &identity] {
        if !path.starts_with('/') || path.starts_with("//") || path.split('/').any(|p| p == "..")
            || path.chars().any(char::is_control) || path == "/"
        {
            return Err("Invalid absolute path");
        }
    }
    let target = normpath(&target);
    cfg.insert("target-path".into(), target.as_str().into());
    let cfg = Value::Object(cfg);
    if !remote(&cfg) && (target == source || target.split('/').any(|p| p == ".snapshots")) {
        return Err("Choose a separate backup destination");
    }
    if configs.iter().any(|(key, other)| (!editing || key != name) && endpoint(other) == endpoint(&cfg)) {
        return Err("Destination already in use");
    }
    Ok(cfg)
}

/// The reason of a rejected configuration, in the user's language.
pub fn validation_message(error: &str) -> String {
    match error {
        "Invalid name" => tr("Use letters, numbers, hyphens or dots in the name."),
        "Name already exists" => tr("That name already exists."),
        "Destination already in use" => tr("Choose a destination other than the one already in use."),
        "Invalid SSH host" => tr("Invalid SSH server."),
        "Invalid SSH port" => tr("The port must be between 1 and 65535."),
        "Invalid SSH user" => tr("Invalid SSH user."),
        "Invalid absolute path" => tr("Enter a valid absolute path."),
        "Choose a separate backup destination" => tr("Choose a destination other than the source and its .snapshots."),
        other => return other.to_string(),
    }
    .to_string()
}

/// A short explanation of why a destination cannot be read.
pub fn destination_error(error: &str) -> &'static str {
    let m = error.to_lowercase();
    if m.contains("no route to host") || m.contains("network is unreachable") {
        tr("No route to the server. Check the network and the destination address.")
    } else if m.contains("connection refused") {
        tr("The server refused the connection. Check the SSH port.")
    } else if m.contains("could not resolve hostname") {
        tr("Could not resolve the server name.")
    } else if m.contains("connection timed out") {
        tr("The server did not respond in time.")
    } else if m.contains("permission denied") {
        tr("Access denied. Check the permissions.")
    } else {
        tr("See the details for the error message.")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Accent,
    Warning,
    Success,
}

/// The summary line of a card.
pub fn headline(rows: &[Row], restore: bool) -> (String, Tone) {
    let count = rows.iter().filter(|r| allowed(r, restore).contains(&"transfer")).count();
    let issue = rows.iter().any(|r| r.target == "invalid");
    let tone = if issue { Tone::Warning } else if count > 0 { Tone::Accent } else { Tone::Success };
    let text = if rows.is_empty() {
        tr("No snapshots").to_string()
    } else if count > 0 {
        crate::trnf!("{count} backup pending", "{count} backups pending", count, count = count)
    } else if issue {
        tr("Check the incomplete backups").to_string()
    } else if !rows.iter().any(|r| r.source == "read-only") {
        tr("No snapshots to back up").to_string()
    } else {
        tr("Backups up to date").to_string()
    };
    (text, tone)
}

/// Badge of a snapshot: label, icon and style class.
pub fn badge(row: &Row) -> (&'static str, &'static str, &'static str) {
    if row.source.is_empty() && (row.target == "valid" || row.target == "legacy") {
        return (tr("Target only"), "drive-harddisk-symbolic", "warning");
    }
    if row.target.is_empty() && row.source == "read-write" {
        return (tr("Cannot transfer"), "changes-allow-symbolic", "dim-label");
    }
    match row.target.as_str() {
        "valid" => (tr("Valid backup"), "object-select-symbolic", "success"),
        "invalid" => (tr("Invalid backup"), "dialog-warning-symbolic", "error"),
        "legacy" => (tr("Metadata pending"), "view-refresh-symbolic", "warning"),
        _ => (tr("Pending"), "document-send-symbolic", "accent"),
    }
}

pub fn source_state(row: &Row) -> &'static str {
    match row.source.as_str() {
        "read-only" => tr("Read-only"),
        "read-write" => tr("Writable"),
        _ => tr("Source missing"),
    }
}

/// State of a systemd unit, as the helper gives it (`None`: not installed).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Unit {
    pub enabled: bool,
    pub active: bool,
}

pub fn units(v: &Value) -> BTreeMap<String, Option<Unit>> {
    match v {
        Value::Object(map) => map
            .iter()
            .map(|(k, s)| {
                let state = s.get("enabled").map(|_| Unit {
                    enabled: s.get("enabled").and_then(Value::bool).unwrap_or(false),
                    active: s.get("active").and_then(Value::bool).unwrap_or(false),
                });
                (k.clone(), state)
            })
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// The timer must also be scheduled; the boot service only enabled.
pub fn unit_on(unit: &str, state: Option<Unit>) -> bool {
    state.is_some_and(|s| s.enabled && (s.active || unit.ends_with(".service")))
}

/// Whether the filters fit beside the selection bar: always at the top of the
/// list or without a selection; else only if both fit in `width`.
pub fn show_filters(at_top: bool, selecting: bool, width: i32, natural: i32) -> bool {
    at_top || !selecting || width <= 0 || natural + 6 <= width
}

/// A date of snbk (“2026-12-21 09:30:00”), as the other applications show dates.
pub fn date_label(text: &str) -> String {
    let iso = text.replacen(' ', "T", 1);
    gtk::glib::DateTime::from_iso8601(&iso, Some(&gtk::glib::TimeZone::local()))
        .ok()
        .and_then(|d| d.format("%e %b %Y, %H:%M").ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(number: i64, source: &str, target: &str) -> Row {
        Row { number, date: String::new(), source: source.into(), target: target.into() }
    }

    #[test]
    fn scoped_plan() {
        let home = vec![
            snapshot(316, "read-only", ""),
            snapshot(315, "read-only", "invalid"),
            snapshot(314, "read-only", "valid"),
            snapshot(313, "read-write", ""),
            snapshot(312, "", "valid"),
        ];
        let only = [("home-local".to_string(), home)];
        let numbers = |jobs: Vec<Job>| jobs.iter().map(|j| j.row.number).collect::<Vec<_>>();
        assert_eq!(numbers(plan(&only, Batch::Clean)), [312]);
        assert_eq!(numbers(plan(&only, Batch::Copy)), [315, 316]);
        let both = [only[0].clone(), ("root-ssh".to_string(), vec![snapshot(94, "read-only", "legacy")])];
        let ops: Vec<_> = plan(&both, Batch::Sync).iter().map(|j| j.op).collect();
        assert_eq!(ops, ["transfer", "transfer", "transfer", "prune"]);
    }

    #[test]
    fn sync_leaves_nothing_to_do() {
        let synced = vec![snapshot(316, "read-only", "valid"), snapshot(313, "read-write", "")];
        assert!(plan(&[("home".into(), synced)], Batch::Sync).is_empty());
    }

    #[test]
    fn operations_per_snapshot() {
        let row = |s: &str, t: &str| Row { number: 1, date: String::new(), source: s.into(), target: t.into() };
        assert_eq!(allowed(&row("read-only", ""), false), ["transfer"]);
        assert_eq!(allowed(&row("read-only", "valid"), false), ["delete"]);
        assert_eq!(allowed(&row("", "valid"), true), ["restore", "delete"]);
        assert_eq!(allowed(&row("", "valid"), false), ["delete"]);
        assert!(allowed(&row("read-write", ""), true).is_empty());
        assert!(obsolete(&row("", "legacy")) && !obsolete(&row("read-only", "valid")));
    }

    fn fields(pairs: &[(&str, Value)]) -> Value {
        Value::Object(pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
    }

    #[test]
    fn editor_checks() {
        let origins = BTreeMap::from([("home".to_string(), "/home".to_string())]);
        let local = |path: &str| fields(&[("config", "home".into()), ("target-mode", "local".into()),
            ("target-path", path.into()), ("automatic", false.into()), ("send-compressed-data", true.into())]);
        let configs = Configs::from([("a".to_string(), fields(&[("target-mode", "local".into()), ("target-path", "/mnt/a".into())]))]);
        let ok = validate("b", &local("/mnt/b/./x/"), &origins, &configs, false).unwrap();
        assert_eq!(ok.text("target-path"), "/mnt/b/x");
        assert_eq!(ok.text("source-path"), "/home");
        assert_eq!(validate("a", &local("/mnt/b"), &origins, &configs, false), Err("Name already exists"));
        assert_eq!(validate("-a", &local("/mnt/b"), &origins, &configs, false), Err("Invalid name"));
        assert_eq!(validate("b", &local("/mnt/a/"), &origins, &configs, false), Err("Destination already in use"));
        assert!(validate("a", &local("/mnt/a"), &origins, &configs, true).is_ok());
        assert_eq!(validate("b", &local("/home"), &origins, &configs, false), Err("Choose a separate backup destination"));
        assert_eq!(validate("b", &local("/home/.snapshots/x"), &origins, &configs, false), Err("Choose a separate backup destination"));
        assert_eq!(validate("b", &local("relative"), &origins, &configs, false), Err("Invalid absolute path"));
        assert_eq!(validate("b", &local("/a/../b"), &origins, &configs, false), Err("Invalid absolute path"));
        let ssh = |host: &str, port: i64| fields(&[("config", "home".into()), ("target-mode", "ssh-push".into()),
            ("target-path", "/backups".into()), ("automatic", true.into()), ("send-compressed-data", true.into()),
            ("ssh-host", host.into()), ("ssh-port", port.into())]);
        assert!(validate("c", &ssh("vault.example", 2222), &origins, &configs, false).is_ok());
        assert_eq!(validate("c", &ssh("-oProxy", 22), &origins, &configs, false), Err("Invalid SSH host"));
        assert_eq!(validate("c", &ssh("vault", 70000), &origins, &configs, false), Err("Invalid SSH port"));
    }

    #[test]
    fn unreachable_destination_is_explained_in_plain_text() {
        let error = "Mon Dec 21 <3> CmdRealpath.cc: ssh: connect to host 192.0.2.34 port 22: No route to host\n'realpath' failed";
        assert_eq!(destination_error(error), "No route to the server. Check the network and the destination address.");
        assert_eq!(destination_error("weird"), "See the details for the error message.");
    }

    #[test]
    fn headlines_and_services() {
        let row = |s: &str, t: &str| Row { number: 1, date: String::new(), source: s.into(), target: t.into() };
        assert_eq!(headline(&[], false), ("No snapshots".into(), Tone::Success));
        assert_eq!(headline(&[row("read-only", "")], false), ("1 backup pending".into(), Tone::Accent));
        assert_eq!(headline(&[row("read-only", "valid"), row("", "invalid")], false).1, Tone::Warning);
        assert_eq!(headline(&[row("read-only", "valid")], false).0, "Backups up to date");
        assert!(unit_on("snapper-sync.service", Some(Unit { enabled: true, active: false })));
        assert!(!unit_on("snapper-backup.timer", Some(Unit { enabled: true, active: false })));
        assert!(!unit_on("snapper-backup.timer", None));
    }

    #[test]
    fn filters_make_room_for_the_selection() {
        assert!(show_filters(true, true, 330, 466));
        assert!(show_filters(false, false, 330, 466));
        assert!(show_filters(false, true, 466, 460) && !show_filters(false, true, 465, 460));
    }
}
