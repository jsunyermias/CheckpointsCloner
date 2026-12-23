//! The cards of the main window: one per backup configuration, with its snapshots and selection.
use super::*;

impl Win {
    pub(super) fn card(self: &Rc<Self>, key: &str, cfg: &Value, multiple: bool, keys: &[String]) -> gtk::Box {
        let card = vbox(0);
        card.add_css_class("card");
        let info = padded(hbox(14), 16);
        card.append(&info);
        let icons = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6)
            .valign(if multiple { gtk::Align::Start } else { gtk::Align::Center }).build();
        if multiple {
            let selector = gtk::CheckButton::builder()
                .active(self.selected.borrow().contains(key))
                .halign(gtk::Align::Center)
                .css_classes(["cloner-selector"])
                .tooltip_text(crate::trf!("Select {name}", name = key))
                .build();
            let (w, k, all) = (self.clone(), key.to_string(), keys.to_vec());
            let handler = selector.connect_toggled(move |s| {
                if s.is_active() {
                    w.selected.borrow_mut().insert(k.clone());
                } else {
                    w.selected.borrow_mut().remove(&k);
                }
                w.update_selection(&all);
            });
            self.selectors.borrow_mut().insert(key.into(), (selector.clone(), handler));
            icons.append(&selector);
        }
        let remote = model::remote(cfg);
        icons.append(&gtk::Image::builder()
            .icon_name(if remote { "network-server-symbolic" } else { "drive-harddisk-symbolic" })
            .pixel_size(32)
            .css_classes(["accent"])
            .build());
        info.append(&icons);
        let route = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).hexpand(true).build();
        route.append(&gtk::Label::builder().label(key).xalign(0.0).css_classes(["title-3"])
            .ellipsize(pango::EllipsizeMode::End).tooltip_text(key).build());
        for (caption, path) in [(tr("Source"), cfg.text("source-path").to_string()), (tr("Target"), model::destination(cfg))] {
            let line = label(&format!("{caption}  ·  {path}"), &["dim-label"]);
            line.set_selectable(true);
            route.append(&line);
        }
        if !remote {
            let space = label("", &["dim-label", "caption"]);
            route.append(&space);
            let file = gio::File::for_path(cfg.text("target-path"));
            glib::spawn_future_local(async move {
                let info = file.query_filesystem_info_future("filesystem::free,filesystem::size", glib::Priority::DEFAULT).await;
                space.set_label(&match info {
                    Ok(i) => crate::trf!("{free} free of {total}",
                        free = glib::format_size(i.attribute_uint64("filesystem::free")),
                        total = glib::format_size(i.attribute_uint64("filesystem::size"))),
                    Err(_) => tr("Free space unknown").to_string(),
                });
            });
        }
        info.append(&route);
        info.append(&self.batch_menu(vec![key.to_string()], key, true));
        let body = adw::Bin::new();
        body.set_child(Some(&padded(label(tr("Reading snapshots…"), &["dim-label"]), 16)));
        card.append(&body);
        self.cards.borrow_mut().insert(key.into(), body);
        card
    }

    pub(super) fn select_visible(self: &Rc<Self>, keys: &[String], active: bool) {
        for key in keys {
            if let Some((selector, handler)) = self.selectors.borrow().get(key) {
                selector.block_signal(handler);
                selector.set_active(active);
                selector.unblock_signal(handler);
            }
        }
        self.selected.replace(if active { keys.iter().cloned().collect() } else { BTreeSet::new() });
        self.update_selection(keys);
    }

    pub(super) fn update_selection(self: &Rc<Self>, keys: &[String]) {
        let chosen: Vec<String> = keys.iter().filter(|k| self.selected.borrow().contains(*k)).cloned().collect();
        let bar = self.selection_bar.borrow().clone();
        while let Some(child) = bar.first_child() {
            bar.remove(&child);
        }
        bar.set_visible(!chosen.is_empty());
        if !chosen.is_empty() {
            let scope = crate::trnf!("{count} selected", "{count} selected", chosen.len(), count = chosen.len());
            bar.append(&gtk::Label::builder().label(&scope).tooltip_text(&scope).ellipsize(pango::EllipsizeMode::End).build());
            let (w, k) = (self.clone(), keys.to_vec());
            bar.append(&icon_button("edit-select-all-symbolic", tr("Select all"), move || w.select_visible(&k, true)));
            let (w, k) = (self.clone(), keys.to_vec());
            bar.append(&icon_button("edit-clear-all-symbolic", tr("Deselect"), move || w.select_visible(&k, false)));
            bar.append(&self.batch_menu(chosen, &scope, false));
        }
        let sync = self.sync_filters.borrow().clone();
        sync();
    }

    /// Reads the snapshots of each configuration, one after another (the
    /// administrator session answers one request at a time).
    pub(super) fn load(self: &Rc<Self>, mut keys: Vec<String>) {
        if keys.is_empty() {
            return;
        }
        let key = keys.remove(0);
        let (w, k, rest) = (self.clone(), key.clone(), keys.clone());
        let (w2, k2) = (self.clone(), key.clone());
        self.request(
            vec!["list".into(), key.as_str().into()],
            move |rows| {
                w.show_rows(&k, &model::rows(&rows));
                w.load(rest);
            },
            Some(Box::new(move |error| {
                let title = tr("Cannot read the destination");
                let row = gtk::Box::builder().spacing(8).margin_start(16).margin_end(16).margin_bottom(14).build();
                row.append(&gtk::Image::builder().icon_name("dialog-warning-symbolic").css_classes(["error"]).build());
                let message = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).hexpand(true).build();
                message.append(&label(title, &[]));
                message.append(&label(model::destination_error(&error), &["caption", "dim-label"]));
                row.append(&message);
                let w3 = w2.clone();
                row.append(&icon_button("dialog-information-symbolic", tr("Error details"), move || crate::panels::error_details(&w3, title, &error)));
                let (w4, k4) = (w2.clone(), k2.clone());
                row.append(&icon_button("view-refresh-symbolic", tr("Retry"), move || w4.load(vec![k4.clone()])));
                if let Some(card) = w2.cards.borrow().get(&k2) {
                    card.set_child(Some(&row));
                }
                w2.load(keys);
            })),
        );
    }

    pub(super) fn show_rows(self: &Rc<Self>, key: &str, rows: &[Row]) {
        let Some(card) = self.cards.borrow().get(key).cloned() else { return };
        let Some(cfg) = self.configs.borrow().get(key).cloned() else { return };
        let (headline, tone) = model::headline(rows, self.restore.get());
        let body = vbox(0);
        card.set_child(Some(&body));
        let status = gtk::Box::builder().spacing(6).margin_start(16).margin_end(16).margin_bottom(14).build();
        if cfg.get("automatic").and_then(Value::bool) == Some(true) {
            status.append(&gtk::Image::builder().valign(gtk::Align::Center).icon_name("alarm-symbolic").pixel_size(16)
                .css_classes(["dim-label"]).tooltip_text(tr("Automatic backups")).build());
        }
        if cfg.get("send-compressed-data").and_then(Value::bool) != Some(false) {
            status.append(&gtk::Image::builder().valign(gtk::Align::Center).icon_name("cloner-archive-symbolic").pixel_size(16)
                .css_classes(["dim-label"]).tooltip_text(tr("Send compressed data when supported by both systems")).build());
        }
        let style = match tone {
            Tone::Warning => "warning",
            Tone::Accent => "accent",
            Tone::Success => "success",
        };
        let head = label(&headline, &["heading", style]);
        head.set_hexpand(true);
        status.append(&head);
        body.append(&status);
        let stale = rows.iter().filter(|r| model::obsolete(r)).count();
        if stale > 0 {
            let l = label(&crate::trf!("Target only: {count}", count = stale), &["warning"]);
            l.set_margin_start(16);
            l.set_margin_bottom(12);
            body.append(&l);
        }
        if let Some(last) = self.events.borrow().iter().find(|e| e.key == key && e.op == "transfer") {
            let result = if last.success { tr("Completed") } else { tr("Failed") };
            let when = last.stamp.format("%e %b %Y, %H:%M").map(|s| s.trim().to_string()).unwrap_or_default();
            let l = label(&format!("{} #{} · {when} · {result}", tr("Last backup this session"), last.number), &["dim-label", "caption"]);
            l.set_margin_start(16);
            l.set_margin_end(16);
            l.set_margin_bottom(14);
            body.append(&l);
        }
        if rows.is_empty() {
            return;
        }
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let group = adw::ExpanderRow::builder().title(format!("{} ({})", tr("Snapshots"), rows.len())).build();
        let listing = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["background"]).build();
        listing.append(&group);
        body.append(&listing);
        let populated = Cell::new(false);
        let (w, k, rows) = (self.clone(), key.to_string(), rows.to_vec());
        group.connect_expanded_notify(move |g| {
            if g.is_expanded() {
                w.expanded.borrow_mut().insert(k.clone());
                if !populated.replace(true) {
                    w.populate(&k, g, &rows);
                }
            } else {
                w.expanded.borrow_mut().remove(&k);
            }
        });
        // Release the borrow before GTK synchronously emits notify::expanded.
        let expanded = self.expanded.borrow().contains(key);
        group.set_expanded(expanded);
    }

    pub(super) fn populate(self: &Rc<Self>, key: &str, group: &adw::ExpanderRow, rows: &[Row]) {
        for record in rows {
            let (badge, icon, style) = model::badge(record);
            let row = adw::ActionRow::builder()
                .title(format!("#{}  ·  {}", record.number, model::date_label(&record.date)))
                .subtitle(format!("{}  ·  {badge}", model::source_state(record)))
                .use_markup(false)
                .build();
            row.add_prefix(&gtk::Image::builder().icon_name(icon).css_classes([style]).build());
            let ops = model::allowed(record, self.restore.get());
            if !ops.is_empty() {
                let menu = gio::Menu::new();
                let actions = gio::SimpleActionGroup::new();
                for op in ops {
                    let action = gio::SimpleAction::new(op, None);
                    let (w, k, n) = (self.clone(), key.to_string(), record.number);
                    action.connect_activate(move |_, _| w.confirm(&k, op, n));
                    actions.add_action(&action);
                    menu.append(Some(model::verb(op)), Some(&format!("copy.{op}")));
                }
                row.insert_action_group("copy", Some(&actions));
                row.add_suffix(&gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&menu)
                    .css_classes(["flat"]).valign(gtk::Align::Center).tooltip_text(format!("#{}", record.number)).build());
            }
            group.add_row(&row);
        }
    }

    pub fn record(&self, key: &str, op: &'static str, number: i64, success: bool) {
        let stamp = glib::DateTime::now_local().unwrap_or_else(|_| glib::DateTime::now_utc().unwrap());
        self.events.borrow_mut().insert(0, Event { stamp, key: key.into(), op, number, success });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a GTK display"]
    fn refresh_preserves_expanded_snapshots() {
        adw::init().unwrap();
        let app = adw::Application::builder().flags(gio::ApplicationFlags::NON_UNIQUE).build();
        app.register(None::<&gio::Cancellable>).unwrap();
        let win = Win::new(&app);
        let card = adw::Bin::new();
        win.cards.borrow_mut().insert("home".into(), card.clone());
        win.configs.borrow_mut().insert("home".into(), Value::Object(Default::default()));
        let refresh = || {
            win.show_rows("home", &[Row {
                number: 1, date: String::new(), source: "read-only".into(), target: String::new(),
            }]);
            let list = card.child().unwrap().last_child().unwrap();
            list.first_child().unwrap().downcast::<adw::ExpanderRow>().unwrap()
        };
        let group = refresh();
        assert!(!group.is_expanded());
        group.set_expanded(true);
        let refreshed = refresh();
        assert!(refreshed.is_expanded());
        refreshed.set_expanded(false);
        assert!(!refresh().is_expanded());
        win.window.close();
    }
}
