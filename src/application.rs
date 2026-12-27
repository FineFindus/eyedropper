use ashpd::desktop::CreateSessionOptions;
use ashpd::desktop::global_shortcuts::NewShortcut;
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, ListShortcutsOptions};

use ashpd::zbus;
use futures::StreamExt;
use futures::channel::oneshot;
use gettextrs::gettext;
use glib::ExitCode;
use tracing::{debug, info};

use adw::prelude::AdwDialogExt;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use search_provider::{IconData, ResultID, ResultMeta, SearchProvider, SearchProviderImpl};

use crate::colors::color::Color;
use crate::config::{self, APP_ID, PKGDATADIR, PROFILE, VERSION};
use crate::widgets::about_window::EyedropperAbout;
use crate::widgets::preferences::preferences_window::PreferencesWindow;
use crate::window::AppWindow;

/// Identifier of color picking shortcut.
const SHORTCUT_PICK_COLOR: &str = "EyedropperColorPick";

mod imp {

    use super::*;
    use adw::subclass::prelude::AdwApplicationImpl;

    #[derive(Default)]
    pub struct App {
        pub(super) settings: std::cell::OnceCell<gio::Settings>,
        pub(super) hold_guard: std::cell::RefCell<Option<gio::ApplicationHoldGuard>>,
        pub(super) shortcuts_started: std::cell::Cell<bool>,
        pub(super) shortcuts_shutdown: std::cell::RefCell<Option<oneshot::Sender<()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for App {
        const NAME: &'static str = "App";
        type Type = super::App;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for App {}

    impl ApplicationImpl for App {
        fn activate(&self) {
            debug!("GtkApplication<App>::activate");
            self.parent_activate();

            let window = self
                .obj()
                .active_window()
                .unwrap_or_else(|| AppWindow::new(&self.obj()).into());
            window.present();
        }

        fn startup(&self) {
            debug!("GtkApplication<App>::startup");
            self.parent_startup();

            // Set icons for shell
            gtk::Window::set_default_icon_name(APP_ID);

            let app = self.obj();
            let settings = gio::Settings::new(APP_ID);
            let _ = self.settings.set(settings.clone());

            settings.connect_changed(
                Some("run-in-background"),
                glib::clone!(
                    #[weak]
                    app,
                    move |settings, _key| {
                        let run_in_background = settings.boolean("run-in-background");

                        glib::MainContext::default().spawn_local(async move {
                            app.setup_background(run_in_background).await;
                        });
                    }
                ),
            );

            let ctx = glib::MainContext::default();
            ctx.spawn_local(glib::clone!(
                #[weak]
                app,
                async move {
                    let app_id =
                        ashpd::AppID::try_from(config::APP_ID).expect("Invalid application ID");

                    if let Err(err) = ashpd::register_host_app(app_id).await {
                        tracing::error!("Failed to register host application: {err}");
                    }

                    let run_in_background = app
                        .imp()
                        .settings
                        .get()
                        .unwrap()
                        .boolean("run-in-background");

                    futures::future::join(app.setup_background(run_in_background), async {
                        if let Err(err) = app.setup_search_provider().await {
                            tracing::error!("Failed to start search provider: {err}");
                        }
                    })
                    .await;
                }
            ));

            app.setup_gactions();
            app.setup_accels();
        }
    }

    impl GtkApplicationImpl for App {}
    impl AdwApplicationImpl for App {}
}

glib::wrapper! {
    pub struct App(ObjectSubclass<imp::App>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionMap, gio::ActionGroup;
}

impl App {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        glib::Object::builder::<Self>()
            .property("application-id", Some(APP_ID))
            .property(
                "resource-base-path",
                Some("/com/github/finefindus/eyedropper/"),
            )
            .build()
    }

    fn active_app_window(&self) -> AppWindow {
        self.active_window().and_downcast::<AppWindow>().unwrap()
    }

    fn setup_gactions(&self) {
        // Clear the history
        let action_clear_history = gio::ActionEntry::builder("clear-history")
            .activate(|app: &Self, _, _| {
                app.active_app_window().clear_history();
            })
            .build();

        // Randomize the current color
        let action_random_color = gio::ActionEntry::builder("random-color")
            .activate(|app: &Self, _, _| {
                // Set the color to a random color
                app.active_app_window().set_color(Color::random());
            })
            .build();

        // Preferences
        let action_preferences = gio::ActionEntry::builder("preferences")
            .activate(|app: &Self, _, _| {
                app.show_preferences_dialog();
            })
            .build();

        // Quit
        let action_quit = gio::ActionEntry::builder("quit")
            .activate(|app: &Self, _, _| {
                // This is needed to trigger the delete event and saving the window state
                app.active_app_window().close();
                app.quit();
            })
            .build();

        // About
        let action_about = gio::ActionEntry::builder("about")
            .activate(|app: &Self, _, _| {
                EyedropperAbout::show(&app.active_app_window());
            })
            .build();

        // Switch to placeholder page
        let action_placeholder = gio::ActionEntry::builder("placeholder")
            .activate(|app: &Self, _, _| {
                app.active_app_window().show_placeholder_page();
            })
            .build();

        self.add_action_entries([
            action_clear_history,
            action_random_color,
            action_preferences,
            action_quit,
            action_about,
            action_placeholder,
        ]);
    }

    // Sets up keyboard shortcuts
    fn setup_accels(&self) {
        self.set_accels_for_action("win.pick-color", &["<Control>p"]);
        self.set_accels_for_action("app.random-color", &["<Control>r"]);
        self.set_accels_for_action("app.preferences", &["<Control>comma"]);
        self.set_accels_for_action("app.quit", &["<Control>w", "<Control>q"]);
    }

    fn show_preferences_dialog(&self) {
        let preferences = PreferencesWindow::new();
        preferences.present(Some(&self.active_app_window()));
        preferences.connect_closed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| {
                app.active_app_window().order_formats();
            }
        ));
    }

    pub fn run(&self) -> ExitCode {
        info!("Eyedropper ({})", APP_ID);
        info!("Version: {} ({})", VERSION, PROFILE);
        info!("Datadir: {}", PKGDATADIR);

        ApplicationExtManual::run(self)
    }

    /// Returns a [`gdk_pixbuf::Pixbuf`] of circular icon rendered in the given color.
    ///
    /// The color should be in a format, that can be parsed by [`gtk::gdk::RGBA`].
    ///
    /// # Panics
    /// This function may panic, if some of the underlying code return [`None`].
    fn icon(color: gdk::RGBA) -> Result<gtk::gdk_pixbuf::Pixbuf, glib::Error> {
        const SIZE: i32 = 48;

        let display = gdk::Display::default().unwrap();
        let theme = gtk::IconTheme::for_display(&display);
        let paintable = theme.lookup_icon(
            "circle-symbolic",
            &[],
            SIZE,
            1,
            gtk::TextDirection::Ltr,
            gtk::IconLookupFlags::FORCE_SYMBOLIC,
        );

        let snapshot = gtk::Snapshot::new();

        let renderer = gtk::gsk::GLRenderer::new();
        renderer.realize(gdk::Surface::NONE)?;
        paintable.snapshot_symbolic(&snapshot, SIZE.into(), SIZE.into(), &[color]);

        let texture = renderer.render_texture(snapshot.to_node().unwrap(), None);
        renderer.unrealize();

        gtk::gdk_pixbuf::Pixbuf::from_stream(
            &gio::MemoryInputStream::from_bytes(&texture.save_to_png_bytes()),
            gio::Cancellable::NONE,
        )
    }

    /// Requests the system to allow the application to run in the background.
    ///
    /// This is used for receiving global shortcuts, while the app is not opened.
    async fn request_background_access(&self, auto_start: bool) -> ashpd::Result<()> {
        let response = ashpd::desktop::background::Background::request()
            .reason(&*gettext(
                "Allow color selection while the application runs in the background",
            ))
            .command(["eyedropper", "--gapplication-service"])
            .auto_start(auto_start)
            .dbus_activatable(false)
            .send()
            .await?
            .response()?;
        tracing::info!(
            "Application has background access: {}",
            response.run_in_background()
        );
        Ok(())
    }

    fn start_global_shortcuts(&self) {
        let imp = self.imp();

        if imp.shortcuts_started.get() {
            return;
        }

        imp.shortcuts_started.set(true);

        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        imp.shortcuts_shutdown.replace(Some(shutdown_tx));

        let app = self.clone();

        glib::MainContext::default().spawn_local(async move {
            let restart = match app.setup_global_shortcuts(shutdown_rx).await {
                Ok(restart) => restart,
                Err(err) => {
                    tracing::error!("Failed to request global shortcuts: {err}");
                    false
                }
            };

            let imp = app.imp();
            imp.shortcuts_shutdown.borrow_mut().take();
            imp.shortcuts_started.set(false);

            // The setting may have been enabled again while the task was stopping.
            if restart
                && imp
                    .settings
                    .get()
                    .is_some_and(|settings| settings.boolean("run-in-background"))
            {
                app.start_global_shortcuts();
            }
        });
    }

    fn stop_global_shortcuts(&self) {
        if let Some(shutdown) = self.imp().shortcuts_shutdown.borrow_mut().take() {
            let _ = shutdown.send(());
        }
    }

    async fn setup_background(&self, run_in_background: bool) {
        if self.flags().contains(gio::ApplicationFlags::IS_SERVICE) {
            let imp = self.imp();

            if run_in_background {
                if imp.hold_guard.borrow().is_none() {
                    imp.hold_guard.replace(Some(self.hold()));
                }
            } else {
                imp.hold_guard.borrow_mut().take();
            }
        }

        if run_in_background {
            self.start_global_shortcuts();
        } else {
            self.stop_global_shortcuts();
        }

        if let Err(err) = self.request_background_access(run_in_background).await {
            tracing::error!("Failed to request background access: {err}");
        }
    }

    async fn setup_search_provider(&self) -> zbus::Result<SearchProvider<App>> {
        let search_provider_path = config::OBJECT_PATH;
        let search_provider_name = format!("{}.SearchProvider", config::APP_ID);
        tracing::debug!(
            "Starting search provider as {} on {}",
            search_provider_name,
            search_provider_path
        );
        SearchProvider::new(self.clone(), search_provider_name, search_provider_path).await
    }

    /// Set up global shortcuts.
    ///
    /// A global shortcut can be used when the application is not focused.
    /// Uses the [Global Shortcuts portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html).
    async fn setup_global_shortcuts(&self, shutdown: oneshot::Receiver<()>) -> ashpd::Result<bool> {
        let identifier = if let Some(root) = self
            .active_window()
            .and_downcast::<AppWindow>()
            .and_then(|window| window.root())
        {
            ashpd::WindowIdentifier::from_native(&root).await
        } else {
            None
        };

        let global_shortcuts = ashpd::desktop::global_shortcuts::GlobalShortcuts::new().await?;
        let session = global_shortcuts
            .create_session(CreateSessionOptions::default())
            .await?;

        let request = global_shortcuts
            .bind_shortcuts(
                &session,
                &[
                    NewShortcut::new(SHORTCUT_PICK_COLOR, gettext("Pick a New Color"))
                        .preferred_trigger(Some("CTRL+p")),
                ],
                identifier.as_ref(),
                BindShortcutsOptions::default(),
            )
            .await?;

        let shortcuts = global_shortcuts
            .list_shortcuts(&session, ListShortcutsOptions::default())
            .await?
            .response()?;

        if shortcuts.shortcuts().is_empty() {
            // request to set shortcuts if none have been set so far
            request.response()?;
        }

        tracing::debug!("Listening for global shortcuts");

        let mut stream = global_shortcuts.receive_activated().await?;

        let listening = async {
            while let Some(shortcut) = stream.next().await {
                if shortcut.shortcut_id() == SHORTCUT_PICK_COLOR {
                    let window = self
                        .active_window()
                        .and_downcast::<AppWindow>()
                        .unwrap_or_else(|| AppWindow::new(self));

                    match window.try_pick_color().await {
                        Ok(()) => {
                            window.present();
                        }
                        Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => {
                            tracing::debug!("Color picking cancelled");
                        }
                        Err(err) => {
                            tracing::error!("{}", err);
                        }
                    }
                }
            }
        };

        futures::pin_mut!(listening);
        futures::pin_mut!(shutdown);

        let cancelled = matches!(
            futures::future::select(listening, shutdown).await,
            futures::future::Either::Right(_)
        );

        session.close().await?;

        Ok(cancelled)
    }
}

impl SearchProviderImpl for App {
    fn activate_result(&self, identifier: ResultID, _terms: &[String], _timestamp: u32) {
        self.activate();
        let window = self.active_app_window();

        if let Ok(rgba) = gdk::RGBA::parse(identifier) {
            window.set_color(rgba.into());
        }

        window.present();
    }

    fn initial_result_set(&self, terms: &[String]) -> Vec<ResultID> {
        terms
            .iter()
            .filter_map(|term| gdk::RGBA::parse(term).ok())
            .map(|color| color.to_string())
            .collect::<Vec<_>>()
    }

    fn result_metas(&self, identifiers: &[ResultID]) -> Vec<ResultMeta> {
        identifiers
            .iter()
            .filter_map(|identifier| {
                Some(
                    ResultMeta::builder(identifier.to_owned(), identifier)
                        .icon_data(IconData::from(
                            &App::icon(gdk::RGBA::parse(identifier).ok()?).ok()?,
                        ))
                        .build(),
                )
            })
            .collect::<Vec<_>>()
    }
}
