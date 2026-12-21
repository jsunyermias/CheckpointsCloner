//! Operations on snapshots: batch menus, confirmations and the progress of a run.
use super::*;

impl Win {
    /// The menu of a card (with its settings) or of the selection.
    pub(super) fn batch_menu(self: &Rc<Self>, keys: Vec<String>, tooltip: &str, settings: bool) -> gtk::MenuButton {
        let items = vbox(0);
        let popover = gtk::Popover::builder().child(&items).css_classes(["menu"]).build();
        let normal = pango::AttrList::new();
        normal.insert(pango::AttrInt::new_weight(pango::Weight::Normal));
        let add = |text: &str, icon: &str, callback: Box<dyn Fn()>| {
            let row = hbox(10);
            row.append(&gtk::Image::builder().icon_name(icon).pixel_size(16).build());
            row.append(&gtk::Label::builder().label(text).xalign(0.0).attributes(&normal).build());
            let item = gtk::Button::builder().child(&row).css_classes(["flat"]).build();
            let p = popover.clone();
            item.connect_clicked(move |_| {
                p.popdown();
                callback();
            });
            items.append(&item);
        };
        if settings {
            use crate::editor::{configure, Mode};
            let key = keys[0].clone();
            let (w, k) = (self.clone(), key.clone());
            add(tr("Edit"), "document-edit-symbolic", Box::new(move || configure(&w, Mode::Edit, Some(&k))));
            let (w, k) = (self.clone(), key.clone());
            add(tr("Duplicate"), "cloner-duplicate-symbolic", Box::new(move || configure(&w, Mode::Duplicate, Some(&k))));
            let (w, k) = (self.clone(), key);
            add(tr("Remove backup configuration"), "user-trash-symbolic", Box::new(move || configure(&w, Mode::Remove, Some(&k))));
            items.append(&gtk::Separator::builder().margin_top(4).margin_bottom(4).build());
        }
        items.append(&gtk::Label::builder()
            .label(if settings { tr("Actions") } else { tooltip })
            .xalign(0.0).margin_start(10).margin_top(4).margin_bottom(4)
            .css_classes(["caption-heading", "dim-label"]).build());
        for (mode, icon) in [(Batch::Copy, "edit-copy-symbolic"), (Batch::Clean, "user-trash-full-symbolic"), (Batch::Sync, "cloner-sync-symbolic")] {
            let (w, k) = (self.clone(), keys.clone());
            add(mode.title(), icon, Box::new(move || w.preview_batch(k.clone(), mode)));
        }
        gtk::MenuButton::builder().icon_name("view-more-symbolic").popover(&popover)
            .valign(gtk::Align::Start).css_classes(["flat"]).tooltip_text(tooltip).build()
    }

    /// Reads the snapshots again, so the confirmation shows exactly what will be done.
    pub(super) fn preview_batch(self: &Rc<Self>, keys: Vec<String>, mode: Batch) {
        fn read(w: Rc<Win>, mut keys: Vec<String>, mut snapshots: Vec<(String, Vec<Row>)>, mode: Batch) {
            if keys.is_empty() {
                w.confirm_batch(snapshots, mode);
                return;
            }
            let key = keys.remove(0);
            let w2 = w.clone();
            w.request(vec!["list".into(), key.as_str().into()], move |rows| {
                let rows = model::rows(&rows);
                w2.show_rows(&key, &rows);
                snapshots.push((key, rows));
                read(w2, keys, snapshots, mode);
            }, None);
        }
        if mode == Batch::Copy {
            read(self.clone(), keys, Vec::new(), mode);
            return;
        }
        let (w, w2) = (self.clone(), self.clone());
        self.request(vec!["supports-prune".into()], move |_| read(w, keys, Vec::new(), mode), Some(Box::new(move |error| {
            w2.toast(if error == "Unsupported operation" { tr("Update the permissions helper and restart the application.") } else { &error });
        })));
    }

    pub(super) fn confirm_batch(self: &Rc<Self>, snapshots: Vec<(String, Vec<Row>)>, mode: Batch) {
        let jobs = model::plan(&snapshots, mode);
        if jobs.is_empty() {
            self.toast(tr("Nothing to do."));
            return;
        }
        let destructive = jobs.iter().any(|j| j.op == "prune");
        let text = self.plan_text(&jobs);
        let dialog = alert(mode.title(), if destructive {
            tr("Backups marked for deletion no longer exist at the source. Deleting them is permanent.")
        } else {
            ""
        });
        let details = gtk::Label::builder().label(&text).xalign(0.0).selectable(true).wrap(true).wrap_mode(pango::WrapMode::WordChar).build();
        dialog.set_extra_child(Some(&gtk::ScrolledWindow::builder().child(&details).max_content_height(260)
            .propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).build()));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("apply", mode.title());
        dialog.set_response_appearance("apply", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        let w = self.clone();
        dialog.connect_response(None, move |_, answer| {
            if answer == "apply" && !w.busy.get() {
                w.run_jobs(jobs.clone(), mode.title());
            }
        });
        dialog.present(Some(&self.window));
    }

    /// The list a batch confirmation shows, grouped by configuration and operation.
    pub fn plan_text(&self, jobs: &[Job]) -> String {
        let configs = self.configs.borrow();
        let mut lines = Vec::new();
        let mut previous: Option<(&str, &str)> = None;
        for job in jobs {
            if previous != Some((&job.key, job.op)) {
                if let Some(cfg) = configs.get(&job.key) {
                    lines.push(String::new());
                    lines.push(format!("{} · {} → {}", job.key, cfg.text("source-path"), model::destination(cfg)));
                }
                lines.push(if job.op == "prune" { tr("Delete from the destination") } else { tr("Copy to the destination") }.into());
                previous = Some((&job.key, job.op));
            }
            lines.push(format!("#{}  ·  {}", job.row.number, model::date_label(&job.row.date)));
        }
        lines.join("\n").trim().to_string()
    }

    /// Runs the jobs one after another; it can stop after the current one.
    pub fn run_jobs(self: &Rc<Self>, jobs: Vec<Job>, title: &str) {
        if jobs.is_empty() {
            return;
        }
        let total = jobs.len();
        let dialog = adw::Dialog::builder().title(title).can_close(false).content_width(380).build();
        let bx = padded(vbox(14), 24);
        dialog.set_child(Some(&bx));
        let heading = gtk::Label::builder().css_classes(["heading"]).wrap(true).build();
        let bar = gtk::ProgressBar::builder().visible(total > 1).build();
        bx.append(&gtk::Spinner::builder().spinning(true).halign(gtk::Align::Center).build());
        bx.append(&heading);
        bx.append(&bar);
        let stop = gtk::Button::builder().label(tr("Stop after this operation")).halign(gtk::Align::Center).css_classes(["pill"]).build();
        bx.append(&stop);
        let stopped = Rc::new(Cell::new(false));
        {
            let stopped = stopped.clone();
            stop.connect_clicked(move |b| {
                stopped.set(true);
                b.set_sensitive(false);
                b.set_label(tr("Finishing the current operation…"));
            });
        }
        dialog.present(Some(&self.window));
        struct Run {
            jobs: Vec<Job>,
            dialog: adw::Dialog,
            heading: gtk::Label,
            bar: gtk::ProgressBar,
            stop: gtk::Button,
            stopped: Rc<Cell<bool>>,
        }
        fn advance(w: Rc<Win>, run: Rc<Run>, index: usize) {
            let total = run.jobs.len();
            if index == total || run.stopped.get() {
                run.dialog.force_close();
                w.toast(&crate::trf!("Operations completed: {done} of {total}", done = index, total = total));
                w.reload();
                return;
            }
            let job = run.jobs[index].clone();
            run.stop.set_visible(index + 1 < total);
            let verb = if job.op == "prune" { tr("Deleting") } else { tr("Copying") };
            run.heading.set_label(&format!("{} · {verb} #{} · {}/{total}", job.key, job.row.number, index + 1));
            run.bar.set_fraction(index as f64 / total as f64);
            let history_op = if job.op == "prune" { "delete" } else { "transfer" };
            let arg = if job.op == "prune" { job.row.to_value() } else { job.row.number.into() };
            let (w2, run2, key) = (w.clone(), run.clone(), job.key.clone());
            let (w3, run3) = (w.clone(), run.clone());
            let number = job.row.number;
            w.request(vec![job.op.into(), job.key.as_str().into(), arg], move |_| {
                w2.record(&key, history_op, number, true);
                advance(w2.clone(), run2, index + 1);
            }, Some(Box::new(move |error| {
                run3.dialog.force_close();
                w3.record(&job.key, history_op, number, false);
                w3.operation_error(number, &error);
            })));
        }
        let run = Rc::new(Run { jobs, dialog, heading, bar, stop, stopped });
        advance(self.clone(), run, 0);
    }

    pub(super) fn operation_error(self: &Rc<Self>, number: i64, error: &str) {
        let dialog = alert(&crate::trf!("Snapshot #{number} failed", number = number), error);
        dialog.add_response("ok", tr("Close"));
        dialog.present(Some(&self.window));
        self.reload();
    }

    /// Confirms one operation on one snapshot.
    pub(super) fn confirm(self: &Rc<Self>, key: &str, op: &'static str, n: i64) {
        let Some(cfg) = self.configs.borrow().get(key).cloned() else { return };
        let heading = format!("{} #{n}", model::verb(op));
        let arrow = if op == "restore" { " ← " } else { " → " };
        let mut body = format!("{key}\n{}{arrow}{}", cfg.text("source-path"), model::destination(&cfg));
        if op == "delete" {
            body = format!("{body}\n{}", tr("Only the backup at the destination will be deleted."));
        }
        if op == "restore" {
            body = format!("{body}\n{}", tr("You may need to restart snapperd to see the snapshot."));
            if self.sync.get() {
                body = format!("{body}\n{}", tr("If it is not the latest backup, synchronize the snapshot numbers afterwards from the main menu."));
            }
        }
        let dialog = alert(&heading, &body);
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("apply", model::verb(op));
        dialog.set_response_appearance("apply", if op == "delete" { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        let (w, key) = (self.clone(), key.to_string());
        dialog.connect_response(None, move |_, answer| {
            if answer != "apply" || w.busy.get() {
                return;
            }
            if op == "transfer" {
                let row = Row { number: n, date: String::new(), source: String::new(), target: String::new() };
                w.run_jobs(vec![Job { key: key.clone(), op: "transfer", row }], Batch::Copy.title());
                return;
            }
            let (w2, k2) = (w.clone(), key.clone());
            let (w3, k3) = (w.clone(), key.clone());
            w.request(vec![op.into(), key.as_str().into(), n.into()], move |_| {
                w2.record(&k2, op, n, true);
                w2.toast(tr("Operation completed"));
                w2.load(vec![k2.clone()]);
            }, Some(Box::new(move |error| {
                w3.record(&k3, op, n, false);
                w3.operation_error(n, &error);
            })));
        });
        dialog.present(Some(&self.window));
    }
}
