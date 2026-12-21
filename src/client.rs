//! The administrator session: one `pkexec` of the helper (`backend.py`), kept
//! open while the window is, with one JSON request and one reply per line.
use crate::i18n::tr;
use crate::json::{self, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};


/// Where snbk is, if snapper-backup is installed.
pub fn snbk() -> Option<&'static str> {
    ["/usr/bin/snbk", "/usr/sbin/snbk"].into_iter().find(|p| std::path::Path::new(p).is_file())
}

#[derive(Default)]
pub struct Helper {
    session: Option<(Child, ChildStdin, BufReader<ChildStdout>)>,
}

impl Helper {
    fn open(&mut self) -> Result<(), String> {
        let mut child = Command::new("/usr/bin/pkexec")
            .arg(crate::helper_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().ok_or("pkexec")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("pkexec")?);
        self.session = Some((child, stdin, stdout));
        Ok(())
    }

    pub fn request(&mut self, args: &[Value]) -> Result<Value, String> {
        let alive = self.session.as_mut().is_some_and(|(child, _, _)| matches!(child.try_wait(), Ok(None)));
        let opened = !alive;
        if !alive {
            self.session = None;
            // Only reading the configurations opens a session (the unlock button)
            if args.first().and_then(Value::str) != Some("configs") {
                return Err(tr("Session closed. Unlock again.").into());
            }
            self.open()?;
        }
        let (_, stdin, stdout) = self.session.as_mut().unwrap();
        let mut line = String::new();
        let sent = writeln!(stdin, "{}", Value::List(args.to_vec()).dump()).and_then(|_| stdin.flush());
        if sent.is_err() || stdout.read_line(&mut line).map_or(true, |n| n == 0) {
            // pkexec: 126 when the dialog is dismissed, 127 when not authorized
            let code = self.session.take().and_then(|(mut child, stdin, _)| {
                drop(stdin);
                child.wait().ok().and_then(|status| status.code())
            });
            return Err(match (opened, code) {
                (false, _) => tr("Session closed. Unlock again."),
                (true, Some(126)) => tr("Authentication cancelled"),
                (true, Some(127)) => tr("Not authorized"),
                (true, _) => tr("Could not authorize the session."),
            }.into());
        }
        let reply = json::parse(line.trim_end())?;
        match reply.get("error") {
            Some(e) => Err(e.str().unwrap_or("Error").to_string()),
            None => Ok(reply.get("data").cloned().unwrap_or(Value::Null)),
        }
    }

    pub fn close(&mut self) {
        if let Some((mut child, stdin, _)) = self.session.take() {
            drop(stdin);
            let _ = child.wait();
        }
    }
}
