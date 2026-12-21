mod appearance;
mod client;
mod editor;
mod i18n;
mod json;
mod model;
mod panels;
mod related;
mod window;

use adw::prelude::*;
use gtk::glib;

fn app_name() -> &'static str {
    i18n::tr("Checkpoints Cloner")
}

const APP_ID: &str = "io.github.jsunyermias.CheckpointsCloner";

/// Where the packages install the administrator helper and the translations.
/// Set when building (`make`); without them, the development layout in /usr/local.
const LIBEXECDIR: &str = match option_env!("LIBEXECDIR") { Some(d) => d, None => "/usr/local/libexec" };
const LOCALEDIR: &str = match option_env!("LOCALEDIR") { Some(d) => d, None => "/usr/local/share/locale" };

/// The administrator helper, run through pkexec.
fn helper_path() -> String {
    format!("{LIBEXECDIR}/checkpoints-cloner-admin")
}

const CSS: &str = "checkbutton.cloner-selector > check { border-radius: 50%; min-width: 18px; min-height: 18px; }";

fn main() -> glib::ExitCode {
    i18n::init("snbk-gtk");
    glib::set_application_name(app_name());
    let id = if cfg!(debug_assertions) && std::env::var_os("CHECKPOINTS_PREVIEW").is_some() {
        "io.github.jsunyermias.CheckpointsCloner.Devel"
    } else {
        APP_ID
    };
    let app = adw::Application::builder().application_id(id).build();
    app.set_accels_for_action("window.close", &["<Control>w", "<Control>q"]);
    app.set_accels_for_action("win.refresh", &["F5", "<Control>r"]);

    app.connect_startup(|_| {
        i18n::apply_direction();
        if let Some(display) = gtk::gdk::Display::default() {
            // Installed icons first; a build run from the project uses its own
            let theme = gtk::IconTheme::for_display(&display);
            theme.add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
            let css = gtk::CssProvider::new();
            css.load_from_string(CSS);
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        gtk::Window::set_default_icon_name(APP_ID);
    });

    app.connect_activate(move |app| {
        if let Some(win) = app.active_window() {
            win.present();
            return;
        }
        window::build(app);
    });

    app.run()
}
