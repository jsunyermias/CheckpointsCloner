//! The main window: one card per backup configuration with its snapshots,
//! selection of several, batches (back up, clean, synchronize) and their progress.
use crate::client::Helper;
use crate::i18n::tr;
use crate::json::Value;
use crate::model::{self, Batch, Configs, Job, Row, Tone, Unit};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[path = "cards.rs"]
mod cards;
#[path = "batch.rs"]
mod batch;

type Shared = Arc<Mutex<Helper>>;
pub type Failed = Option<Box<dyn FnOnce(String)>>;

/// An operation of this session, for the history.
pub struct Event {
    pub stamp: glib::DateTime,
    pub key: String,
    pub op: &'static str,
    pub number: i64,
    pub success: bool,
}

pub struct Win {
    pub window: adw::ApplicationWindow,
    overlay: adw::ToastOverlay,
    menu: gio::Menu,
    backend: Shared,
    pub busy: Cell<bool>,
    expanded: RefCell<HashSet<String>>,
    selected: RefCell<BTreeSet<String>>,
    cards: RefCell<HashMap<String, adw::Bin>>,
    selectors: RefCell<HashMap<String, (gtk::CheckButton, glib::SignalHandlerId)>>,
    pub events: RefCell<Vec<Event>>,
    filter_mode: Cell<u32>,
    automatic_only: Cell<bool>,
    pub configs: RefCell<Configs>,
    pub restore: Cell<bool>,
    pub services: RefCell<BTreeMap<String, Option<Unit>>>,
    pub sync: Cell<bool>,
    /// What is made insensitive during a request
    controls: RefCell<gtk::Widget>,
    spinner: RefCell<gtk::Spinner>,
    selection_bar: RefCell<gtk::Box>,
    sync_filters: RefCell<Rc<dyn Fn()>>,
}

fn helper() -> Shared {
    Arc::new(Mutex::new(Helper::default()))
}

pub fn icon_button(icon: &str, tooltip: &str, callback: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    b.connect_clicked(move |_| callback());
    b
}

pub fn padded<W: IsA<gtk::Widget>>(widget: W, size: i32) -> W {
    widget.set_margin_start(size);
    widget.set_margin_end(size);
    widget.set_margin_top(size);
    widget.set_margin_bottom(size);
    widget
}

fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).build();
    for c in classes {
        l.add_css_class(c);
    }
    l
}

/// Type filter whose width does not change with the label shown: every
/// option is measured, also those of the other entries.
fn type_filter() -> gtk::DropDown {
    let labels = [tr("All"), tr("Local"), "SSH"];
    let dropdown = gtk::DropDown::from_strings(&labels);
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let stack = gtk::Stack::builder().hhomogeneous(true).build();
        for text in labels {
            stack.add_named(&gtk::Label::builder().label(text).xalign(0.0).build(), Some(text));
        }
        item.set_child(Some(&stack));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let (Some(stack), Some(text)) = (
            item.child().and_downcast::<gtk::Stack>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) else {
            return;
        };
        stack.set_visible_child_name(&text.string());
    });
    dropdown.set_factory(Some(&factory));
    dropdown.set_hexpand(false);
    dropdown
}

pub fn alert(heading: &str, body: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(Some(heading), None);
    dialog.set_body_use_markup(false);
    dialog.set_body(body);
    dialog
}

impl Win {
    pub fn new(app: &adw::Application) -> Rc<Win> {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(crate::app_name())
            .default_width(690)
            .default_height(740)
            .width_request(330)
            .height_request(410)
            .build();
        let overlay = adw::ToastOverlay::new();
        window.set_content(Some(&overlay));
        let win = Rc::new(Win {
            window,
            overlay,
            menu: gio::Menu::new(),
            backend: helper(),
            busy: Cell::new(false),
            expanded: Default::default(),
            selected: Default::default(),
            cards: Default::default(),
            selectors: Default::default(),
            events: Default::default(),
            filter_mode: Cell::new(0),
            automatic_only: Cell::new(false),
            configs: Default::default(),
            restore: Cell::new(false),
            services: Default::default(),
            sync: Cell::new(false),
            controls: RefCell::new(gtk::Box::new(gtk::Orientation::Vertical, 0).upcast()),
            spinner: RefCell::new(gtk::Spinner::new()),
            selection_bar: RefCell::new(hbox(4)),
            sync_filters: RefCell::new(Rc::new(|| {})),
        });
        win.install_actions();
        {
            let w = win.clone();
            win.window.connect_close_request(move |_| {
                if w.busy.get() {
                    w.toast(tr("Wait for the current operation to finish."));
                    return glib::Propagation::Stop;
                }
                if let Ok(mut b) = w.backend.lock() {
                    b.close();
                }
                glib::Propagation::Proceed
            });
        }
        win.welcome();
        win
    }

    fn install_actions(self: &Rc<Self>) {
        crate::appearance::install(&self.window, &self.overlay);
        crate::i18n::install_action(&self.window, &self.overlay);
        let simple = |name: &str, enabled: bool, f: Box<dyn Fn()>| {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| f());
            action.set_enabled(enabled);
            self.window.add_action(&action);
        };
        let w = self.clone();
        simple("history", false, Box::new(move || crate::panels::history(&w)));
        let w = self.clone();
        simple("snapper-sync", false, Box::new(move || crate::panels::confirm_sync(&w)));
        let w = self.clone();
        simple("services", false, Box::new(move || crate::panels::services(&w)));
        let w = self.clone();
        simple("about", true, Box::new(move || crate::panels::about(&w)));
        let w = self.clone();
        simple("refresh", true, Box::new(move || {
            // Only with a session open
            if w.window.lookup_action("history").is_some_and(|a| a.is_enabled()) {
                w.reload();
            }
        }));
        // Sections: the history and system items apart from the application's own
        let records = gio::Menu::new();
        records.append(Some(tr("Operation history")), Some("win.history"));
        records.append(Some(tr("Synchronize snapshot numbers…")), Some("win.snapper-sync"));
        records.append(Some(tr("Services")), Some("win.services"));
        self.menu.append_section(None, &records);
        if let Some(related) = crate::related::install(&self.window, crate::APP_ID) {
            self.menu.append_section(None, &related);
        }
        let general = gio::Menu::new();
        general.append_submenu(Some(tr("Appearance")), &crate::appearance::menu());
        general.append_submenu(Some(tr("Language")), &crate::i18n::language_menu());
        general.append(Some(tr("About Checkpoints Cloner")), Some("win.about"));
        self.menu.append_section(None, &general);
    }

    fn enable(&self, name: &str, on: bool) {
        if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(on);
        }
    }

    pub fn toast(&self, text: &str) {
        self.overlay.add_toast(adw::Toast::new(&glib::markup_escape_text(text)));
    }

    fn header(&self) -> adw::HeaderBar {
        let h = adw::HeaderBar::new();
        let menu = gtk::PopoverMenu::from_model(Some(&self.menu));
        crate::i18n::limit_submenu(&menu, tr("Language"), 13);
        h.pack_end(&gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text(tr("Main menu"))
            .popover(&menu)
            .primary(true)
            .build());
        h
    }

    pub fn welcome(self: &Rc<Self>) {
        let view = adw::ToolbarView::new();
        view.add_top_bar(&self.header());
        self.overlay.set_child(Some(&view));
        let page = adw::StatusPage::builder().icon_name(crate::APP_ID).title(crate::app_name()).build();
        view.set_content(Some(&page));
        let controls = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).halign(gtk::Align::Center).build();
        page.set_child(Some(&controls));
        let detail = if crate::client::snbk().is_none() {
            tr("snbk is missing. Real backups require snapper-backup, available on Fedora 44 and later.")
        } else if !std::path::Path::new(&crate::helper_path()).is_file() {
            tr("Install the permissions helper with ./preview.sh --install-permissions.")
        } else {
            let unlock = gtk::Button::builder().label(tr("Unlock")).css_classes(["suggested-action", "pill"]).build();
            let w = self.clone();
            unlock.connect_clicked(move |_| w.open_session());
            controls.append(&unlock);
            tr("Manage local and remote backups of your Snapper snapshots.")
        };
        page.set_description(Some(detail));
        self.controls.replace(view.upcast());
        let spinner = gtk::Spinner::new();
        controls.append(&spinner);
        self.spinner.replace(spinner);
    }

    /// Sends a request to the helper. Only one at a time: while
    /// one runs, the window's controls are insensitive and another request
    /// fails at once, so no caller waits for a reply that never comes.
    pub fn request(self: &Rc<Self>, cmd: Vec<Value>, done: impl FnOnce(Value) + 'static, failed: Failed) {
        if self.busy.get() {
            let wait = tr("Wait for the current operation to finish.").to_string();
            match failed {
                Some(f) => f(wait),
                None => self.toast(&wait),
            }
            return;
        }
        self.busy.set(true);
        let op = cmd.first().and_then(Value::str).unwrap_or("").to_string();
        let spinner = self.spinner.borrow().clone();
        spinner.start();
        spinner.set_tooltip_text(Some(match op.as_str() {
            "transfer" | "delete" | "restore" => model::verb(&op),
            _ => tr("Refreshing…"),
        }));
        self.controls.borrow().set_sensitive(false);
        let backend = self.backend.clone();
        let w = self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || match backend.lock() {
                Ok(mut b) => b.request(&cmd),
                Err(_) => Err("Session unavailable".into()),
            })
            .await
            .unwrap_or_else(|_| Err("Session unavailable".into()));
            w.busy.set(false);
            spinner.stop();
            w.controls.borrow().set_sensitive(true);
            match (result, failed) {
                (Ok(data), _) => done(data),
                (Err(e), Some(f)) => f(e),
                (Err(e), None) => {
                    let dialog = alert(tr("Operation failed"), &e);
                    dialog.add_response("ok", tr("Close"));
                    dialog.present(Some(&w.window));
                }
            }
        });
    }

    fn open_session(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        self.events.borrow_mut().clear();
        // Unlocking can be cancelled: a notice, not an error dialog
        let (w, w2) = (self.clone(), self.clone());
        self.request(vec!["configs".into()], move |data| w.show_configs(&data), Some(Box::new(move |e| w2.toast(&e))));
    }

    pub fn reload(self: &Rc<Self>) {
        let w = self.clone();
        self.request(vec!["configs".into()], move |data| w.show_configs(&data), None);
    }

    fn show_configs(self: &Rc<Self>, data: &Value) {
        let parts = data.list();
        let configs = match parts.first() {
            Some(Value::Object(map)) => map.clone(),
            _ => Configs::new(),
        };
        self.configs.replace(configs);
        self.restore.set(parts.get(1).and_then(Value::bool).unwrap_or(false));
        self.services.replace(parts.get(2).map(model::units).unwrap_or_default());
        self.sync.set(parts.get(3).and_then(Value::bool).unwrap_or(false));
        self.render();
    }

    /// Rebuilds the list of configurations from the last data read.
    fn render(self: &Rc<Self>) {
        self.enable("history", true);
        self.enable("services", true);
        self.enable("snapper-sync", self.sync.get());
        let configs = self.configs.borrow().clone();
        self.cards.borrow_mut().clear();
        self.selectors.borrow_mut().clear();
        self.expanded.borrow_mut().retain(|k| configs.contains_key(k));
        self.selected.borrow_mut().retain(|k| configs.contains_key(k));
        let content = adw::ToolbarView::new();
        self.controls.replace(content.clone().upcast());
        let header = self.header();
        let w = self.clone();
        header.pack_start(&icon_button("list-add-symbolic", tr("New backup configuration"), move || crate::editor::configure(&w, crate::editor::Mode::Create, None)));
        let w = self.clone();
        header.pack_start(&icon_button("view-refresh-symbolic", tr("Refresh"), move || w.reload()));
        let spinner = gtk::Spinner::new();
        header.pack_end(&spinner);
        self.spinner.replace(spinner);
        content.add_top_bar(&header);
        let timer = self.services.borrow().get("snapper-backup.timer").copied().flatten();
        if timer.is_some_and(|t| !(t.enabled && t.active)) && configs.values().any(|c| c.get("automatic").and_then(Value::bool) == Some(true)) {
            let idle = adw::Banner::builder()
                .title(tr("Automatic backups do not run: the snbk timer is off"))
                .button_label(tr("Turn on"))
                .revealed(true)
                .build();
            let w = self.clone();
            idle.connect_button_clicked(move |_| crate::panels::set_service(&w, "snapper-backup.timer", true, None));
            content.add_top_bar(&idle);
        }
        self.overlay.set_child(Some(&content));
        if configs.is_empty() {
            content.set_content(Some(&adw::StatusPage::builder()
                .icon_name("folder-symbolic")
                .title(tr("No backup configurations"))
                .description(tr("Press + to create your first backup configuration."))
                .build()));
            return;
        }

        let area = padded(vbox(18), 16);
        let mode = self.filter_mode.get();
        let keys: Vec<String> = configs.iter()
            .filter(|(_, c)| mode == 0 || c.text("target-mode") == ["", "local", "ssh-push"][mode as usize])
            .filter(|(_, c)| !self.automatic_only.get() || c.get("automatic").and_then(Value::bool) == Some(true))
            .map(|(k, _)| k.clone())
            .collect();
        self.selected.borrow_mut().retain(|k| keys.contains(k));
        let multiple = configs.len() > 1;
        if !multiple {
            self.selected.borrow_mut().clear();
        }
        let filters = hbox(6);
        let modes = type_filter();
        modes.set_selected(mode);
        let automatic = gtk::CheckButton::builder().label(tr("Automatic only")).active(self.automatic_only.get()).build();
        {
            let (w, m, a) = (self.clone(), modes.clone(), automatic.clone());
            let changed = Rc::new(move || {
                w.filter_mode.set(m.selected());
                w.automatic_only.set(a.is_active());
                w.render();
            });
            let c = changed.clone();
            modes.connect_selected_notify(move |_| c());
            automatic.connect_toggled(move |_| changed());
        }
        filters.append(&modes);
        filters.append(&automatic);
        // The vertical padding slides too, so the panel collapses smoothly
        filters.set_margin_top(16);
        filters.set_margin_bottom(2);
        let slider = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(200)
            .valign(gtk::Align::Start)
            .child(&filters)
            .reveal_child(true)
            .build();
        let selection = gtk::Box::builder().spacing(4).hexpand(true).halign(gtk::Align::End)
            .valign(gtk::Align::Center).margin_top(16).margin_bottom(2).build();
        self.selection_bar.replace(selection.clone());
        let toolbar = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(0)
            .min_children_per_line(1)
            .max_children_per_line(2)
            .margin_start(16)
            .margin_end(16)
            .build();
        toolbar.append(&slider);
        toolbar.append(&selection);
        let panel = vbox(0);
        panel.append(&adw::Clamp::builder().child(&toolbar).maximum_size(640).margin_bottom(4).build());
        let scroll = gtk::ScrolledWindow::builder()
            .child(&adw::Clamp::builder().child(&area).maximum_size(640).build())
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        panel.append(&scroll);

        // With a selection, the filters hide while scrolling if both do not fit
        let adjustment = scroll.vadjustment();
        let sync: Rc<dyn Fn()> = {
            let (toolbar, slider, selection, filters, adjustment) = (toolbar.clone(), slider.clone(), selection.clone(), filters.clone(), adjustment.clone());
            Rc::new(move || {
                let natural = filters.measure(gtk::Orientation::Horizontal, -1).1 + selection.measure(gtk::Orientation::Horizontal, -1).1;
                let at_top = adjustment.value() <= adjustment.lower();
                slider.set_reveal_child(model::show_filters(at_top, selection.is_visible(), toolbar.width(), natural));
            })
        };
        {
            let watched: Rc<RefCell<Option<(gtk::gdk::Surface, glib::SignalHandlerId)>>> = Default::default();
            let (s, w2) = (sync.clone(), watched.clone());
            toolbar.connect_map(move |t| {
                if let Some(surface) = t.native().and_then(|n| n.surface()) {
                    let s = s.clone();
                    let id = surface.connect_layout(move |_, _, _| s());
                    w2.replace(Some((surface, id)));
                }
            });
            toolbar.connect_unmap(move |_| {
                if let Some((surface, id)) = watched.take() {
                    surface.disconnect(id);
                }
            });
            let s = sync.clone();
            adjustment.connect_value_changed(move |_| s());
        }
        self.sync_filters.replace(sync);
        self.update_selection(&keys);
        content.set_content(Some(&panel));
        if keys.is_empty() {
            area.append(&gtk::Label::new(Some(tr("No matches"))));
        }
        for key in &keys {
            area.append(&self.card(key, &configs[key], multiple, &keys));
        }
        self.load(keys);
    }

}

pub fn build(app: &adw::Application) {
    let win = Win::new(app);
    win.window.present();
}
