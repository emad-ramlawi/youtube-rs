mod install;

use std::{
    cell::Cell,
    env,
    error::Error,
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use webkit6::{
    gdk, gio, glib, gtk, prelude::*, AutoplayPolicy, CacheModel, CookiePersistentStorage,
    HardwareAccelerationPolicy, LoadEvent, NavigationPolicyDecision, NetworkSession,
    PolicyDecisionType, Settings, WebContext, WebView, WebsitePolicies,
};

const HOME: &str = "https://www.youtube.com/";
const APP_ID: &str = "io.github.medosolo.youtube";
/// Public IP as seen by the page's own network route (WebKit's network process,
/// which VPN split-tunnel rules may treat differently from this process).
const PUBLIC_IP_JS: &str =
    "const r = await fetch('https://api.ipify.org'); return (await r.text()).trim();";
/// Playback position of YouTube's main player, in seconds.
const CURRENT_TIME_JS: &str =
    "(() => { const v = document.querySelector('#movie_player video'); return v ? v.currentTime : 0; })()";
/// Autoplay safety net for a freshly loaded watch page: YouTube's own autoplay does
/// not always start, leaving the player "unstarted" (-1) or "cued" (5). Waits up to
/// 10 s for the player; a playing, buffering or paused video is left alone.
const AUTOPLAY_JS: &str = "if (location.pathname !== '/watch') return;
    for (let i = 0; i < 40; i++) {
        const p = document.getElementById('movie_player');
        const state = p && p.getPlayerState ? p.getPlayerState() : null;
        if (state === -1 || state === 5) return p.playVideo();
        if (state !== null) return;
        await new Promise(resolve => setTimeout(resolve, 250));
    }";

fn main() -> Result<(), Box<dyn Error>> {
    if let Some(arg) = env::args().nth(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "youtube — a minimal YouTube-only window\n\n\
                     Usage: youtube [--install | --help | --version]\n\n\
                     --install       Install app, menu entry and desktop shortcut\n\n\
                     Ctrl+W           Close window\n\
                     Ctrl+Q           Close all windows and quit\n\
                     Ctrl+R / F5      Reload\n\
                     Alt+Left/Right   Back / forward (also the title-bar arrows)\n\
                     Alt+Home         YouTube home\n\
                     F11              Toggle fullscreen\n\n\
                     Data: $XDG_DATA_HOME/youtube (default ~/.local/share/youtube)\n\
                     Cache: $XDG_CACHE_HOME/youtube (default ~/.cache/youtube)\n\n\
                     Reopens your last YouTube page, and videos playing from the saved time."
                );
                return Ok(());
            }
            "-V" | "--version" => {
                println!("youtube {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--install" => return install::install(),
            _ => return Err(format!("unknown argument: {arg}; use --help").into()),
        }
    }

    let data = glib::user_data_dir().join("youtube");
    let cache = glib::user_cache_dir().join("youtube");
    fs::create_dir_all(&data)?;
    fs::create_dir_all(&cache)?;
    // WebKit's directory and cookie APIs take UTF-8 strings.
    let data = path_string(&data)?;
    let cache = path_string(&cache)?;

    // The window identity must match the installed .desktop basename.
    glib::set_prgname(Some(APP_ID));
    glib::set_application_name("YouTube");
    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    // GTK4 uses the application ID as the Wayland app_id and the program name for X11.
    app.connect_startup(|_| gtk::Window::set_default_icon_name(APP_ID));
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            open_window(app, &data, &cache);
        }
    });
    let status = app.run_with_args(&[APP_ID]);
    if status != glib::ExitCode::SUCCESS {
        return Err(format!("application exited with {status:?}").into());
    }
    Ok(())
}

fn path_string(path: &Path) -> Result<String, Box<dyn Error>> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("path is not valid UTF-8: {}", path.display()).into())
}

fn rememberable_uri(uri: &str) -> bool {
    if !allowed_navigation_uri(uri) {
        return false;
    }
    let Ok(uri) = glib::Uri::parse(uri, glib::UriFlags::NONE) else {
        return false;
    };
    uri.host().is_some_and(|host| {
        matches!(
            host.to_ascii_lowercase().as_str(),
            "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
        )
    }) && !matches!(
        uri.path().trim_end_matches('/'),
        "/signin" | "/logout" | "/redirect"
    )
}

fn allowed_navigation_uri(uri: &str) -> bool {
    let Ok(uri) = glib::Uri::parse(uri, glib::UriFlags::NONE) else {
        return false;
    };
    uri.scheme().eq_ignore_ascii_case("https")
        && uri.userinfo().is_none()
        && matches!(uri.port(), -1 | 443)
        && uri.host().is_some_and(|host| {
            let host = host.to_ascii_lowercase();
            host == "youtube.com"
                || host.ends_with(".youtube.com")
                // Google account and consent pages are needed for YouTube login.
                // Keep these exact: unrelated Google sites remain out of scope.
                || matches!(host.as_str(), "accounts.google.com" | "consent.google.com")
        })
}

fn open_window(app: &gtk::Application, data: &str, cache: &str) {
    let session = NetworkSession::new(Some(data), Some(cache));
    if let Some(cookies) = session.cookie_manager() {
        cookies.set_persistent_storage(
            &format!("{data}/cookies.sqlite"),
            CookiePersistentStorage::Sqlite,
        );
    }
    session.connect_download_started(|_, download| download.cancel());

    // WebKitGTK 6 always runs web processes in its bubblewrap sandbox.
    let context = WebContext::new();
    // Keep useful network/disk caching without a browser's back/forward page cache.
    context.set_cache_model(CacheModel::DocumentBrowser);

    let settings = Settings::builder()
        .hardware_acceleration_policy(HardwareAccelerationPolicy::Always)
        .enable_mediasource(true)
        .enable_media_capabilities(true)
        .enable_fullscreen(true)
        .enable_page_cache(false)
        .enable_developer_extras(false)
        .javascript_can_open_windows_automatically(false)
        // Autoplay: the restored video starts as soon as the window opens.
        .media_playback_requires_user_gesture(false)
        .build();
    let missing: Vec<&str> = DISABLED_FEATURES
        .into_iter()
        .filter(|feature| !disable_feature(&settings, feature))
        .collect();

    let view = WebView::builder()
        .web_context(&context)
        .network_session(&session)
        .settings(&settings)
        .website_policies(&autoplay_with_sound())
        .build();

    let last_url_file = Rc::new(Path::new(data).join("last-url"));
    let start_uri = fs::read_to_string(&*last_url_file)
        .ok()
        .map(|uri| uri.trim().to_owned())
        .filter(|uri| rememberable_uri(uri))
        .unwrap_or_else(|| HOME.to_owned());
    let window = attach_window(app, &view, last_url_file);
    window.present();
    view.grab_focus();
    // Shown on screen (not just stderr) because the app is usually started from the menu.
    if !missing.is_empty() {
        gtk::AlertDialog::builder()
            .modal(true)
            .message("A WebKit workaround is no longer active")
            .detail(format!(
                "This WebKit version has no {} feature, so it could not be turned off. \
                 If the page stops reacting to the mouse after scrolling, see \
                 \"Troubleshooting\" in the README.",
                missing.join(" / ")
            ))
            .build()
            .show(Some(&window));
    }

    view.load_uri(&start_uri);
}

/// Puts a web view in its own window and connects the per-view behavior.
/// Used for the first window and for every "Open Link in New Window".
fn attach_window(
    app: &gtk::Application,
    view: &WebView,
    last_url_file: Rc<PathBuf>,
) -> gtk::ApplicationWindow {
    view.set_background_color(&gdk::RGBA::new(0.06, 0.06, 0.06, 1.0));
    // The app remembers its size (KDE's window rule remembers the position).
    let size_file = last_url_file.with_file_name("window-size");
    let (width, height, maximized) = read_window_size(&size_file);

    // Title bar: [back] [forward] [icon]   page title   IP [window buttons]. The app
    // draws it because desktop title bars cannot hold app buttons; GTK hides it in
    // fullscreen.
    let back = nav_button(view, "go-previous-symbolic", "Back (Alt+Left)", |v| {
        v.go_back()
    });
    let forward = nav_button(view, "go-next-symbolic", "Forward (Alt+Right)", |v| {
        v.go_forward()
    });
    let title = gtk::Label::builder()
        .label("YouTube")
        // No "title" style class: the theme draws that larger than the system font.
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let ip_label = gtk::Label::builder().css_classes(["dim-label"]).build();
    let header = gtk::HeaderBar::builder().title_widget(&title).build();
    // The desktop's button layout may start with "icon"; the icon goes after the arrows.
    if let Some(layout) = gtk::Settings::default().and_then(|s| s.gtk_decoration_layout()) {
        header.set_decoration_layout(Some(&layout.replace("icon", "")));
    }
    header.pack_start(&back);
    header.pack_start(&forward);
    header.pack_start(
        &gtk::Image::builder()
            .icon_name(APP_ID)
            .pixel_size(20)
            .build(),
    );
    header.pack_end(&ip_label);

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("YouTube")
        .titlebar(&header)
        .default_width(width)
        .default_height(height)
        .maximized(maximized)
        .child(view)
        .build();

    // URI notifications include YouTube's pushState navigation between videos.
    // With several windows, the most recently navigated page is remembered.
    let file = last_url_file.clone();
    let arrows = (back.clone(), forward.clone());
    view.connect_uri_notify(move |view| {
        update_arrows(view, &arrows);
        if let Some(uri) = view.uri().filter(|uri| rememberable_uri(uri)) {
            save_last_url(&file, &uri);
        }
    });

    // On close, save the video URL with the current playback time (like YouTube's
    // "Copy video URL at current time") so the next launch resumes there. The page
    // gets 0.5 s to answer; a stuck page never keeps the window open.
    let asked = Rc::new(Cell::new(false));
    let weak_view = view.downgrade();
    let file = last_url_file.clone();
    window.connect_close_request(move |window| {
        if asked.replace(true) {
            return glib::Propagation::Proceed;
        }
        save_window_size(&size_file, window);
        let Some(view) = weak_view.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let Some(uri) = view.uri().filter(|uri| rememberable_uri(uri)) else {
            return glib::Propagation::Proceed;
        };
        let (file, closing) = (file.clone(), window.clone());
        view.evaluate_javascript(
            CURRENT_TIME_JS,
            None,
            None,
            gio::Cancellable::NONE,
            move |time| {
                let seconds = time.map(|value| value.to_double()).unwrap_or(0.0);
                if seconds >= 1.0 {
                    if let Some(uri) = with_start_time(&uri, seconds as u64) {
                        save_last_url(&file, &uri);
                    }
                }
                closing.close();
            },
        );
        let closing = window.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(500), move || {
            if let Some(window) = closing.upgrade() {
                window.close();
            }
        });
        glib::Propagation::Stop
    });

    // Restrict document navigation, not subresources: video, images and scripts
    // must still load from YouTube's Google CDN hosts.
    view.connect_decide_policy(|_, decision, kind| {
        if !matches!(
            kind,
            PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction
        ) {
            return false;
        }
        let Some(navigation) = decision.downcast_ref::<NavigationPolicyDecision>() else {
            decision.ignore();
            return true;
        };
        let allowed = navigation
            .navigation_action()
            .and_then(|a| a.request())
            .and_then(|r| r.uri())
            .is_some_and(|uri| allowed_navigation_uri(&uri));
        if !allowed {
            decision.ignore();
            return true;
        }
        // Allowed new-window requests continue to the `create` handler below.
        // Script-initiated popups without a user gesture are blocked by WebKit
        // (`javascript_can_open_windows_automatically` is off).
        false
    });

    // "Open Link in New Window" and target=_blank links: a related view shares
    // this window's session, cookies, settings and web process.
    let app_weak = app.downgrade();
    view.connect_create(move |view, action| {
        let uri = action.request().and_then(|r| r.uri())?;
        if !allowed_navigation_uri(&uri) {
            return None;
        }
        let app = app_weak.upgrade()?;
        let settings = WebViewExt::settings(view)?;
        let new_view = WebView::builder()
            .related_view(view)
            .settings(&settings)
            .website_policies(&autoplay_with_sound())
            .build();
        let new_window = attach_window(&app, &new_view, last_url_file.clone());
        let weak = new_window.downgrade();
        new_view.connect_ready_to_show(move |view| {
            if let Some(window) = weak.upgrade() {
                window.present();
                view.grab_focus();
            }
        });
        Some(new_view.upcast())
    });
    // window.close() from the page.
    let weak = window.downgrade();
    view.connect_close(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });

    // Page title in the middle of the title bar, public IP on the right (refreshed on
    // every full page load); the window (taskbar) title carries both.
    let (weak, shown_ip) = (window.downgrade(), ip_label.clone());
    view.connect_title_notify(move |view| {
        let page = page_title(view);
        title.set_label(&page);
        if let Some(window) = weak.upgrade() {
            window.set_title(Some(&window_title(&page, &shown_ip.label())));
        }
    });
    let weak = window.downgrade();
    let arrows = (back, forward);
    view.connect_load_changed(move |view, event| {
        update_arrows(view, &arrows);
        if event != LoadEvent::Finished {
            return;
        }
        // Full loads only: on open, reload and new windows. YouTube's in-page
        // navigation between videos autoplays by itself.
        view.call_async_javascript_function(
            AUTOPLAY_JS,
            None,
            None,
            None,
            gio::Cancellable::NONE,
            |_| {},
        );
        let (weak, weak_view, ip) = (weak.clone(), view.downgrade(), ip_label.clone());
        view.call_async_javascript_function(
            PUBLIC_IP_JS,
            None,
            None,
            None,
            gio::Cancellable::NONE,
            move |result| {
                let Ok(value) = result else { return };
                let text = value.to_str();
                // Only ever show a valid address.
                if text.parse::<IpAddr>().is_err() {
                    return;
                }
                ip.set_label(&text);
                if let (Some(window), Some(view)) = (weak.upgrade(), weak_view.upgrade()) {
                    window.set_title(Some(&window_title(&page_title(&view), &text)));
                }
            },
        );
    });
    // WebKit fullscreens the toplevel window itself for video fullscreen requests.
    view.connect_load_failed(|_, _, _, error| {
        // Cancellation happens during ordinary redirects and blocked navigation.
        if !error.matches(webkit6::NetworkError::Cancelled) {
            eprintln!("YouTube could not load: {error}. Press Ctrl+R to retry.");
        }
        false
    });
    view.connect_web_process_terminated(|_, reason| {
        eprintln!("YouTube web process stopped ({reason:?}). Press Ctrl+R to reload.");
    });

    // Capture phase: app shortcuts take priority over the page's own key handling.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak_view = view.downgrade();
    let weak_window = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        let (Some(view), Some(window)) = (weak_view.upgrade(), weak_window.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = state.contains(gdk::ModifierType::ALT_MASK);
        use gdk::Key as k;
        match key {
            // Close every window so each saves its playback position.
            k::q | k::Q if ctrl => {
                if let Some(app) = window.application() {
                    app.windows().iter().for_each(gtk::Window::close);
                }
            }
            k::w | k::W if ctrl => window.close(),
            k::r | k::R if ctrl => view.reload(),
            k::F5 => view.reload(),
            k::Left if alt => view.go_back(),
            k::Right if alt => view.go_forward(),
            k::Home if alt => view.load_uri(HOME),
            k::F11 => window.set_fullscreened(!window.is_fullscreen()),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    window
}

/// WebKit's default lets videos autoplay only when muted.
fn autoplay_with_sound() -> WebsitePolicies {
    WebsitePolicies::builder()
        .autoplay(AutoplayPolicy::Allow)
        .build()
}

/// A title-bar history button, greyed out until there is somewhere to go.
fn nav_button(view: &WebView, icon: &str, tooltip: &str, go: fn(&WebView)) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .sensitive(false)
        // Keyboard focus stays on the page (Space must not press the button).
        .can_focus(false)
        .build();
    let weak_view = view.downgrade();
    button.connect_clicked(move |_| {
        if let Some(view) = weak_view.upgrade() {
            go(&view);
        }
    });
    button
}

/// webkit6 has no back/forward-list "changed" signal, so this runs on every URI
/// change (including YouTube's pushState navigation) and load event.
fn update_arrows(view: &WebView, (back, forward): &(gtk::Button, gtk::Button)) {
    back.set_sensitive(view.can_go_back());
    forward.set_sensitive(view.can_go_forward());
}

fn page_title(view: &WebView) -> String {
    view.title()
        .filter(|title| !title.is_empty())
        .map_or_else(|| "YouTube".to_owned(), |title| title.to_string())
}

/// Window (taskbar) title: the page title, plus the public IP once known.
fn window_title(page: &str, ip: &str) -> String {
    if ip.is_empty() {
        page.to_owned()
    } else {
        format!("{page} — {ip}")
    }
}

/// `width height maximized` from the size file, or 1200 × 800 if missing or invalid.
fn read_window_size(file: &Path) -> (i32, i32, bool) {
    fs::read_to_string(file)
        .ok()
        .and_then(|text| {
            let mut fields = text.split_whitespace();
            let width = fields.next()?.parse::<i32>().ok()?;
            let height = fields.next()?.parse::<i32>().ok()?;
            let maximized = fields.next()? == "1";
            Some((width.clamp(400, 16384), height.clamp(300, 16384), maximized))
        })
        .unwrap_or((1200, 800, false))
}

/// Saves the current size (GTK4 does not update the default size on resize). A
/// half-screen snapped window is saved at its snapped size. While maximized the
/// previous normal size is kept; fullscreen saves nothing.
fn save_window_size(file: &Path, window: &gtk::ApplicationWindow) {
    if window.is_fullscreen() {
        return;
    }
    let maximized = window.is_maximized();
    let (width, height) = if maximized {
        let (width, height, _) = read_window_size(file);
        (width, height)
    } else {
        (window.width(), window.height())
    };
    if width > 0 && height > 0 {
        let state = format!("{width} {height} {}", u8::from(maximized));
        if let Err(error) = fs::write(file, state) {
            eprintln!("Could not save the window size: {error}");
        }
    }
}

fn save_last_url(file: &Path, uri: &str) {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let result = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(file)
        .and_then(|mut file| file.write_all(uri.as_bytes()));
    if let Err(error) = result {
        eprintln!("Could not save the last YouTube URL: {error}");
    }
}

/// A watch-page URL with YouTube's `t=` start time; `None` for other pages.
fn with_start_time(uri: &str, seconds: u64) -> Option<String> {
    let parsed = glib::Uri::parse(uri, glib::UriFlags::NONE).ok()?;
    if parsed.path().trim_end_matches('/') != "/watch" {
        return None;
    }
    let (base, rest) = uri.split_once('?')?;
    let query = rest.split('#').next().unwrap_or_default();
    let time = format!("t={seconds}s");
    let mut params: Vec<&str> = query
        .split('&')
        .filter(|param| !param.is_empty() && !param.starts_with("t="))
        .collect();
    params.push(&time);
    Some(format!("{base}?{}", params.join("&")))
}

/// WebKit features this app turns off. `cargo test` checks they still exist, so a
/// WebKit update that renames one cannot silently bring its problem back.
///
/// - `ServiceWorkers`: YouTube's worker otherwise keeps an extra ~100 MiB web process
///   alive; offline and push features are unused here.
/// - `ThreadedScrolling`: WebKitGTK 2.54.3/2.54.4 bug. After a (touchpad) scroll the
///   page's rendering updates can stop for good (`requestAnimationFrame` never fires),
///   so hover, clicks and navigation die while the video keeps playing. Scrolling on
///   the main thread avoids it.
const DISABLED_FEATURES: [&str; 2] = ["ServiceWorkers", "ThreadedScrolling"];

fn find_feature(identifier: &str) -> Option<webkit6::Feature> {
    let features = Settings::all_features()?;
    (0..features.length())
        .filter_map(|i| features.get(i))
        .find(|f| f.identifier().as_deref() == Some(identifier))
}

/// Returns false (and warns on stderr) if this WebKit no longer has the feature.
fn disable_feature(settings: &Settings, identifier: &str) -> bool {
    let Some(feature) = find_feature(identifier) else {
        eprintln!(
            "WARNING: WebKit has no \"{identifier}\" feature any more; it was not disabled. \
             See README \"Troubleshooting\"."
        );
        return false;
    };
    settings.set_feature_enabled(&feature, false);
    true
}

#[cfg(test)]
mod tests {
    use super::{allowed_navigation_uri, find_feature, with_start_time, DISABLED_FEATURES};

    #[test]
    fn disabled_webkit_features_still_exist() {
        for feature in DISABLED_FEATURES {
            assert!(
                find_feature(feature).is_some(),
                "installed WebKit no longer has the {feature} feature; re-check the workaround"
            );
        }
    }

    #[test]
    fn adds_start_time_to_watch_urls_only() {
        assert_eq!(
            with_start_time("https://www.youtube.com/watch?v=abc", 754).as_deref(),
            Some("https://www.youtube.com/watch?v=abc&t=754s")
        );
        assert_eq!(
            with_start_time("https://www.youtube.com/watch?v=abc&t=10s&list=L#x", 99).as_deref(),
            Some("https://www.youtube.com/watch?v=abc&list=L&t=99s")
        );
        assert_eq!(with_start_time("https://www.youtube.com/", 5), None);
        assert_eq!(
            with_start_time("https://www.youtube.com/results?search_query=a", 5),
            None
        );
    }

    #[test]
    fn allows_https_youtube_documents() {
        for uri in [
            "https://www.youtube.com/",
            "https://youtube.com/watch?v=test",
            "https://m.youtube.com/",
            "https://consent.youtube.com/",
            "https://WWW.YouTube.COM:443/results?search_query=rust",
        ] {
            assert!(allowed_navigation_uri(uri), "rejected {uri}");
        }
    }

    #[test]
    fn allows_google_sign_in_and_consent() {
        for uri in [
            "https://accounts.google.com/ServiceLogin?service=youtube",
            "https://accounts.google.com/v3/signin/identifier?continue=https%3A%2F%2Fwww.youtube.com%2F",
            "https://accounts.google.com/CheckCookie",
            "https://consent.google.com/",
            "https://ACCOUNTS.GOOGLE.COM:443/signin/v2/challenge/pwd",
        ] {
            assert!(allowed_navigation_uri(uri), "rejected {uri}");
        }
    }

    #[test]
    fn blocks_other_origins_and_schemes() {
        for uri in [
            "https://example.com/",
            "https://youtube.com.evil.test/",
            "https://notyoutube.com/",
            "https://youtube.com@evil.test/",
            "https://evil.test@youtube.com/",
            "https://www.youtube.com:8443/",
            "https://google.com/",
            "https://www.google.com/",
            "https://mail.google.com/",
            "https://myaccount.google.com/",
            "https://accounts.google.com.evil.test/",
            "https://evil.accounts.google.com/",
            "https://notaccounts.google.com/",
            "https://consent.google.com.evil.test/",
            "https://accounts.google.com@evil.test/",
            "https://evil.test@accounts.google.com/",
            "https://accounts.google.com:8443/",
            "http://accounts.google.com/",
            "http://youtube.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,test",
            "about:blank",
            "//youtube.com/",
            "not a url",
            "",
        ] {
            assert!(!allowed_navigation_uri(uri), "allowed {uri}");
        }
    }
}
