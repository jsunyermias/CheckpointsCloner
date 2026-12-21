//! Dialogs of the main menu: operation history (this session and the system
//! journal), the systemd services of snapper-backup, snapper-sync and About.
use crate::i18n::tr;
use crate::json::Value;
use crate::model;
use crate::window::{alert, padded, Failed, Win};
use adw::prelude::*;
use gtk::{glib, pango};
use std::cell::Cell;
use std::rc::Rc;

/// The systemd units of the “Services” panel: unit, title, description.
pub const SERVICES: [(&str, &str, &str); 2] = [
    ("snapper-backup.timer", crate::i18n::mark("Automatic backups"),
     crate::i18n::mark("snapper-backup.timer runs the backups of the configurations marked as automatic.")),
    ("snapper-sync.service", crate::i18n::mark("Synchronize numbers at boot"),
     crate::i18n::mark("snapper-sync.service runs snapper-sync at system start, before snapper creates snapshots. Requires snapper 0.13.1 or later.")),
];

pub fn error_details(win: &Rc<Win>, title: &str, error: &str) {
    let dialog = adw::AlertDialog::new(Some(title), None);
    let details = gtk::Label::builder().xalign(0.0).selectable(true).wrap(true).wrap_mode(pango::WrapMode::WordChar)
        .css_classes(["monospace", "caption"]).build();
    details.set_text(error);
    dialog.set_extra_child(Some(&gtk::ScrolledWindow::builder().child(&details).max_content_height(300)
        .propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).build()));
    dialog.add_response("ok", tr("Close"));
    dialog.present(Some(&win.window));
}

fn format_time(date: &glib::DateTime, seconds: bool) -> String {
    date.format(if seconds { "%e %b %Y, %H:%M:%S" } else { "%e %b %Y, %H:%M" })
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn journal_page(win: &Rc<Win>) -> adw::Bin {
    let page = adw::Bin::new();
    page.set_child(Some(&gtk::Spinner::builder().spinning(true).halign(gtk::Align::Center).valign(gtk::Align::Center).build()));
    let (p1, p2) = (page.clone(), page.clone());
    win.request(vec!["journal".into()], move |entries| {
        let entries = entries.list().to_vec();
        if entries.is_empty() {
            p1.set_child(Some(&adw::StatusPage::builder()
                .title(tr("No snbk entries"))
                .description(tr("The system has no retained messages from snbk or its service."))
                .icon_name("document-open-recent-symbolic")
                .build()));
            return;
        }
        let area = padded(gtk::Box::new(gtk::Orientation::Vertical, 12), 16);
        area.append(&gtk::Label::builder().label(tr("Latest 200 available messages. Some backups may be missing."))
            .wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).build());
        let listing = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        area.append(&listing);
        for entry in entries {
            let f = entry.list();
            let stamp = f.first().and_then(Value::int).unwrap_or(0);
            let source = f.get(1).and_then(Value::str).unwrap_or("");
            let message = f.get(2).and_then(Value::str).unwrap_or("");
            let error = f.get(3).and_then(Value::str).is_some_and(|p| ["0", "1", "2", "3"].contains(&p));
            let when = glib::DateTime::from_unix_local(stamp).map(|d| format_time(&d, true)).unwrap_or_default();
            let row = padded(gtk::Box::new(gtk::Orientation::Vertical, 5), 12);
            row.append(&gtk::Label::builder().label(format!("{when} · {source}")).xalign(0.0)
                .css_classes(["caption", if error { "error" } else { "dim-label" }]).build());
            row.append(&gtk::Label::builder().label(message).xalign(0.0).selectable(true).wrap(true)
                .wrap_mode(pango::WrapMode::WordChar).use_markup(false).build());
            listing.append(&row);
        }
        p1.set_child(Some(&gtk::ScrolledWindow::builder().child(&area).hscrollbar_policy(gtk::PolicyType::Never).build()));
    }, Some(Box::new(move |error| {
        let reason = if error == "Unsupported operation" || error == "Reload backup configurations" {
            tr("Update the permissions helper and restart the application.").to_string()
        } else {
            error
        };
        p2.set_child(Some(&adw::StatusPage::builder()
            .title(tr("Could not read the journal"))
            .icon_name("dialog-warning-symbolic")
            .description(glib::markup_escape_text(&reason))
            .build()));
    })));
    page
}

pub fn history(win: &Rc<Win>) {
    // A dialog with breakpoints needs a minimum size
    let dialog = adw::Dialog::builder().title(tr("Operation history")).content_width(440).content_height(480)
        .width_request(360).height_request(294).build();
    let view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    view.add_top_bar(&header);
    let listing = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    for e in win.events.borrow().iter() {
        let result = if e.success { tr("Completed") } else { tr("Failed") };
        let row = adw::ActionRow::builder()
            .title(format!("{} #{} · {}", model::verb(e.op), e.number, e.key))
            .subtitle(format!("{} · {result}", format_time(&e.stamp, false)))
            .use_markup(false)
            .build();
        row.add_prefix(&gtk::Image::builder()
            .icon_name(if e.success { "object-select-symbolic" } else { "dialog-warning-symbolic" })
            .css_classes([if e.success { "success" } else { "error" }])
            .build());
        listing.append(&row);
    }
    let session: gtk::Widget = if win.events.borrow().is_empty() {
        adw::StatusPage::builder().title(tr("No operations this session")).icon_name("document-open-recent-symbolic").build().upcast()
    } else {
        gtk::ScrolledWindow::builder().child(&padded(listing, 16)).build().upcast()
    };
    // Same tabs as the main window of btrfs Volumes: a wide switcher in the
    // header bar, moved to a bottom bar when the dialog is narrow
    let stack = adw::ViewStack::new();
    stack.add_titled_with_icon(&session, Some("session"), tr("This session"), "document-open-recent-symbolic");
    stack.add_titled_with_icon(&journal_page(win), Some("journal"), tr("System journal"), "text-x-generic-symbolic");
    let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).build();
    header.set_title_widget(Some(&switcher));
    let bar = adw::ViewSwitcherBar::builder().stack(&stack).build();
    view.add_bottom_bar(&bar);
    view.set_content(Some(&stack));
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth, 400.0, adw::LengthUnit::Sp));
    narrow.add_setter(&header, "show-title", Some(&false.to_value()));
    narrow.add_setter(&bar, "reveal", Some(&true.to_value()));
    dialog.add_breakpoint(narrow);
    dialog.set_child(Some(&view));
    dialog.present(Some(&win.window));
}

pub fn set_service(win: &Rc<Win>, unit: &str, on: bool, failed: Failed) {
    let w = win.clone();
    win.request(vec!["set-service".into(), unit.into(), on.into()], move |_| w.reload(), failed);
}

pub fn services(win: &Rc<Win>) {
    // Same frame as the operation history, sized to its content: no tabs, no scrolling
    let dialog = adw::Dialog::builder().title(tr("Services")).content_width(440).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    let area = padded(gtk::Box::new(gtk::Orientation::Vertical, 12), 16);
    area.append(&gtk::Label::builder()
        .label(tr("systemd units shipped with snapper-backup. They apply to the whole system."))
        .wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    let group = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    area.append(&group);
    view.set_content(Some(&area));
    dialog.set_child(Some(&view));
    for (unit, title, description) in SERVICES {
        let state = win.services.borrow().get(unit).copied().flatten();
        let installed = win.services.borrow().get(unit).is_some_and(Option::is_some);
        let subtitle = if installed { tr(description).to_string() } else { format!("{} {}", tr(description), tr("Not installed.")) };
        let row = adw::SwitchRow::builder()
            .title(tr(title))
            .subtitle(subtitle)
            .active(model::unit_on(unit, state))
            .sensitive(installed)
            .build();
        group.append(&row);
        // Only the user's changes; a failed one puts the switch back
        let reverting = Rc::new(Cell::new(false));
        let w = win.clone();
        row.connect_active_notify(move |row| {
            if reverting.get() {
                return;
            }
            let wanted = row.is_active();
            let (r, back, w2) = (row.clone(), reverting.clone(), w.clone());
            let failed = move |error: String| {
                back.set(true);
                r.set_active(!wanted);
                back.set(false);
                w2.toast(&error);
            };
            if w.busy.get() {
                return failed(tr("Wait for the current operation to finish.").into());
            }
            set_service(&w, unit, wanted, Some(Box::new(failed)));
        });
    }
    dialog.present(Some(&win.window));
}

pub fn confirm_sync(win: &Rc<Win>) {
    let dialog = alert(tr("Synchronize snapshot numbers?"),
        tr("snapper-sync creates in each source an empty folder with the highest number its backups have, so snapper does not reuse numbers already backed up after a restore."));
    dialog.add_response("cancel", tr("Cancel"));
    dialog.add_response("apply", tr("Synchronize"));
    dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    dialog.set_default_response(Some("cancel"));
    let w = win.clone();
    dialog.connect_response(None, move |_, answer| {
        if answer != "apply" {
            return;
        }
        let w2 = w.clone();
        w.request(vec!["snapper-sync".into()], move |output| {
            let result = alert(tr("Snapshot numbers synchronized"), output.str().unwrap_or(""));
            result.add_response("ok", tr("Close"));
            result.present(Some(&w2.window));
        }, None);
    });
    dialog.present(Some(&win.window));
}

pub fn about(win: &Rc<Win>) {
    adw::AboutDialog::builder()
        .application_name(crate::app_name())
        .application_icon(crate::APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .comments(tr("Backups of Snapper snapshots with snbk"))
        .website("https://snapper.io/")
        .license_type(gtk::License::Gpl30)
        .build()
        .present(Some(&win.window));
}
