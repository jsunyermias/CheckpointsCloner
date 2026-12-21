//! Creating, editing, duplicating and removing backup configurations
//! (`/etc/snapper/backup-configs/NAME.json`, written by the helper).
use crate::i18n::tr;
use crate::json::Value;
use crate::model;
use crate::window::{alert, icon_button, padded, Win};
use adw::prelude::*;
use gtk::{glib, pango};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Create,
    Edit,
    Duplicate,
    Remove,
}

pub fn configure(win: &Rc<Win>, mode: Mode, key: Option<&str>) {
    let key = key.map(str::to_string);
    if mode == Mode::Remove {
        let Some(key) = key else { return };
        let Some(cfg) = win.configs.borrow().get(&key).cloned() else { return };
        let dialog = alert(tr("Remove the backup configuration?"),
            &format!("{key}\n{}\n\n{}", model::destination(&cfg), tr("Existing backups will be kept.")));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("remove", tr("Remove"));
        dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        let w = win.clone();
        dialog.connect_response(None, move |_, answer| {
            if answer == "remove" {
                let w2 = w.clone();
                w.request(vec!["remove-config".into(), key.as_str().into()], move |_| w2.reload(), None);
            }
        });
        dialog.present(Some(&win.window));
        return;
    }
    let w = win.clone();
    win.request(vec!["sources".into()], move |origins| {
        let origins: BTreeMap<String, String> = match origins {
            Value::Object(map) => map.into_iter().filter_map(|(k, v)| Some((k, v.str()?.to_string()))).collect(),
            _ => BTreeMap::new(),
        };
        editor(&w, mode, key, origins);
    }, None);
}

fn entry(group: &adw::PreferencesGroup, caption: &str, value: &str) -> adw::EntryRow {
    let field = adw::EntryRow::builder().title(caption).text(value).build();
    group.add(&field);
    field
}

/// A button beside the field that fills it with a chosen folder or file.
fn picker(win: &Rc<Win>, field: &adw::EntryRow, caption: &str, folder: bool) {
    let (w, f, title) = (win.clone(), field.clone(), caption.to_string());
    field.add_suffix(&icon_button("folder-open-symbolic", caption, move || {
        let chooser = gtk::FileDialog::builder().title(&title).modal(true).build();
        let (w, f) = (w.clone(), f.clone());
        glib::spawn_future_local(async move {
            let chosen = if folder {
                chooser.select_folder_future(Some(&w.window)).await
            } else {
                chooser.open_future(Some(&w.window)).await
            };
            if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                f.set_text(&path.to_string_lossy());
            }
        });
    }));
}

fn editor(win: &Rc<Win>, mode: Mode, key: Option<String>, origins: BTreeMap<String, String>) {
    if origins.is_empty() {
        win.toast(tr("There are no Snapper configurations on Btrfs."));
        return;
    }
    let cfg = key.as_ref().and_then(|k| win.configs.borrow().get(k).cloned()).unwrap_or(Value::Object(Default::default()));
    let editing = mode == Mode::Edit;
    let title = match mode {
        Mode::Edit => tr("Edit backup configuration"),
        Mode::Duplicate => tr("Duplicate backup configuration"),
        _ => tr("New backup configuration"),
    };
    let dialog = adw::Dialog::builder().title(title).content_width(470).content_height(640).build();
    let view = adw::ToolbarView::new();
    dialog.set_child(Some(&view));
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    let cancel = gtk::Button::with_label(tr("Cancel"));
    let d = dialog.clone();
    cancel.connect_clicked(move |_| {
        d.close();
    });
    header.pack_start(&cancel);
    let save = gtk::Button::builder().label(tr("Save")).css_classes(["suggested-action"]).build();
    header.pack_end(&save);
    view.add_top_bar(&header);
    let area = padded(gtk::Box::new(gtk::Orientation::Vertical, 18), 16);
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&area).hscrollbar_policy(gtk::PolicyType::Never).build()));
    let group = |title: &str| {
        let g = adw::PreferencesGroup::builder().title(title).build();
        area.append(&g);
        g
    };

    let origin = group(tr("Source"));
    let initial = match (&key, mode) {
        (Some(k), Mode::Edit) => k.clone(),
        (Some(k), _) => format!("{k}-2"),
        _ => String::new(),
    };
    let name = entry(&origin, tr("Name"), &initial);
    name.set_editable(!editing);
    let keys: Vec<String> = origins.keys().cloned().collect();
    let labels: Vec<&str> = keys.iter().map(String::as_str).collect();
    let source = adw::ComboRow::builder().title(tr("Snapper configuration")).model(&gtk::StringList::new(&labels)).build();
    origin.add(&source);
    let mount = adw::ActionRow::builder().title(tr("Mount point")).use_markup(false).build();
    origin.add(&mount);
    let current = keys.iter().position(|k| k == cfg.text("config"));
    source.set_selected(match (current, &key) {
        (Some(i), _) => i as u32,
        (None, Some(_)) => gtk::INVALID_LIST_POSITION,
        (None, None) => 0,
    });
    let update_mount = {
        let (keys, origins, mount) = (keys.clone(), origins.clone(), mount.clone());
        move |s: &adw::ComboRow| {
            let subtitle = keys.get(s.selected() as usize).and_then(|k| origins.get(k)).map_or("—", String::as_str);
            mount.set_subtitle(subtitle);
        }
    };
    update_mount(&source);
    source.connect_selected_notify(update_mount);

    let target = group(tr("Target"));
    let kind = adw::ComboRow::builder().title(tr("Type")).model(&gtk::StringList::new(&[tr("Local"), "SSH"])).build();
    target.add(&kind);
    let was_ssh = model::remote(&cfg);
    kind.set_selected(was_ssh as u32);
    let path = if editing { cfg.text("target-path") } else { "" };
    let local = entry(&target, tr("Folder"), if was_ssh { "" } else { path });
    picker(win, &local, tr("Folder"), true);
    let remote_path = entry(&target, tr("Remote folder"), if was_ssh { path } else { "" });
    let host = entry(&target, tr("Server"), cfg.text("ssh-host"));
    let port = entry(&target, tr("Port"), &cfg.get("ssh-port").and_then(Value::int).unwrap_or(22).to_string());
    port.set_input_purpose(gtk::InputPurpose::Digits);
    let user = entry(&target, tr("User"), cfg.text("ssh-user"));
    let identity = entry(&target, tr("SSH key path"), cfg.text("ssh-identity"));
    picker(win, &identity, tr("SSH key path"), false);
    let update_mode = {
        let (local, ssh_fields) = (local.clone(), [remote_path.clone(), host.clone(), port.clone(), user.clone(), identity.clone()]);
        move |k: &adw::ComboRow| {
            let ssh = k.selected() == 1;
            local.set_visible(!ssh);
            for f in &ssh_fields {
                f.set_visible(ssh);
            }
        }
    };
    update_mode(&kind);
    kind.connect_selected_notify(update_mode);

    let prefs = group(tr("Preferences"));
    let auto = adw::SwitchRow::builder()
        .title(tr("Automatic backups"))
        .subtitle(tr("Requires an active snbk timer. It also deletes obsolete backups."))
        .active(editing && cfg.get("automatic").and_then(Value::bool) == Some(true))
        .build();
    let compressed = adw::SwitchRow::builder()
        .title(tr("Send compressed data"))
        .subtitle(tr("When supported by both systems"))
        .active(cfg.get("send-compressed-data").and_then(Value::bool) != Some(false))
        .build();
    prefs.add(&auto);
    prefs.add(&compressed);
    let problem = gtk::Label::builder().wrap(true).wrap_mode(pango::WrapMode::WordChar).visible(false)
        .css_classes(["error"]).margin_start(12).margin_end(12).margin_bottom(10).build();
    view.add_bottom_bar(&problem);

    let failed = {
        let (dialog, view, problem) = (dialog.clone(), view.clone(), problem.clone());
        Rc::new(move |error: String| {
            dialog.set_can_close(true);
            view.set_sensitive(true);
            problem.set_label(&error);
            problem.set_visible(true);
        })
    };
    let (w, dialog_ref) = (win.clone(), dialog.clone());
    save.connect_clicked(move |_| {
        let dialog = &dialog_ref;
        let ssh = kind.selected() == 1;
        let Some(config) = keys.get(source.selected() as usize) else {
            return failed(tr("Choose a source.").into());
        };
        let mut values = BTreeMap::from([
            ("config".to_string(), Value::from(config.as_str())),
            ("target-mode".to_string(), (if ssh { "ssh-push" } else { "local" }).into()),
            ("target-path".to_string(), (if ssh { &remote_path } else { &local }).text().trim().into()),
            ("automatic".to_string(), auto.is_active().into()),
            ("send-compressed-data".to_string(), compressed.is_active().into()),
        ]);
        if ssh {
            values.insert("ssh-host".into(), host.text().trim().into());
            let text = port.text();
            let Some(number) = text.trim().parse::<i64>().ok().filter(|_| text.trim().len() <= 5 && text.trim().bytes().all(|b| b.is_ascii_digit())) else {
                return failed(tr("Invalid port.").into());
            };
            values.insert("ssh-port".into(), number.into());
            for (field, attr) in [(&user, "ssh-user"), (&identity, "ssh-identity")] {
                if !field.text().trim().is_empty() {
                    values.insert(attr.into(), field.text().trim().into());
                }
            }
        }
        let new_name = if editing { key.clone().unwrap_or_default() } else { name.text().trim().to_string() };
        let values = Value::Object(values);
        if let Err(e) = model::validate(&new_name, &values, &origins, &w.configs.borrow(), editing) {
            return failed(model::validation_message(e));
        }
        dialog.set_can_close(false);
        view.set_sensitive(false);
        let (w2, d2) = (w.clone(), dialog.clone());
        let f2 = failed.clone();
        w.request(vec![(if editing { "edit" } else { "create" }).into(), new_name.as_str().into(), values], move |_| {
            d2.set_can_close(true);
            d2.close();
            w2.reload();
        }, Some(Box::new(move |e| f2(e))));
    });
    dialog.present(Some(&win.window));
}
