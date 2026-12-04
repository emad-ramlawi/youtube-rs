use std::{env, error::Error, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use webkit6::{glib, gtk};

use crate::{path_string, APP_ID};

pub(crate) const ICON: &[u8] = include_bytes!("../assets/io.github.medosolo.youtube.svg");

pub fn install() -> Result<(), Box<dyn Error>> {
    let home = glib::home_dir();
    let data = glib::user_data_dir();
    let desktop = glib::user_special_dir(glib::UserDirectory::Desktop)
        .filter(|path| path != &home)
        .unwrap_or_else(|| home.join("Desktop"));
    let binary = home.join(".local/bin/youtube");
    let launcher = data.join(format!("applications/{APP_ID}.desktop"));
    let shortcut = desktop.join(format!("{APP_ID}.desktop"));
    let icon = data.join(format!("icons/hicolor/256x256/apps/{APP_ID}.png"));
    let vector_icon = data.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
    let entry = desktop_entry(&binary, &icon)?;
    for path in [&binary, &launcher, &shortcut, &icon, &vector_icon] {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
    }

    // PNG works even when the desktop's SVG icon plugin is unavailable.
    use gtk::gdk_pixbuf::prelude::PixbufLoaderExt;
    let loader = gtk::gdk_pixbuf::PixbufLoader::with_type("svg")?;
    loader.write(ICON)?;
    loader.close()?;
    let pixbuf = loader
        .pixbuf()
        .ok_or("could not render the application icon")?;
    pixbuf.savev(&icon, "png", &[])?;
    fs::write(&vector_icon, ICON)?;

    // Copy first, then replace: this also works when updating a running install.
    let temporary = binary.with_extension(format!("install-{}", std::process::id()));
    let copy_result = (|| -> std::io::Result<()> {
        fs::copy(env::current_exe()?, &temporary)?;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755))?;
        fs::rename(&temporary, &binary)
    })();
    if copy_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    copy_result?;
    fs::write(&launcher, &entry)?;
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o644))?;
    fs::write(&shortcut, entry)?;
    fs::set_permissions(&shortcut, fs::Permissions::from_mode(0o755))?;

    refresh_cache(
        "update-desktop-database",
        &[launcher.parent().unwrap().as_os_str()],
    );
    refresh_cache("kbuildsycoca6", &["--noincremental".as_ref()]);
    let kwin_rule = remember_window_geometry();

    println!(
        "Installed YouTube\n  App: {}\n  Menu: {}\n  Desktop: {}\n  Icon: {}\n\n\
         Open YouTube from your application menu or desktop.\n\
         Run --install again after rebuilding to update the installed app.\n\
         Close any already-running YouTube window, then reopen from the menu.",
        binary.display(),
        launcher.display(),
        shortcut.display(),
        icon.display(),
    );
    if kwin_rule {
        println!("KDE remembers the window position (KWin rule \"{KWIN_RULE_NAME}\").");
    }
    Ok(())
}

const KWIN_RULE_NAME: &str = "YouTube: remember position";

/// Wayland apps cannot set their own position, so on KDE add a KWin window rule
/// (group named after the app ID) that remembers it when a window closes. The app
/// remembers its own size: KWin does not remember the size of snapped windows.
/// Other rules are kept; rerunning the installer updates this one in place.
fn remember_window_geometry() -> bool {
    let config = |args: &[&str]| Command::new(args[0]).args(&args[1..]).output().ok();
    let Some(output) = config(&[
        "kreadconfig6",
        "--file",
        "kwinrulesrc",
        "--group",
        "General",
        "--key",
        "rules",
    ]) else {
        return false; // Not KDE Plasma 6.
    };
    let existing = String::from_utf8_lossy(&output.stdout);
    let mut rules: Vec<&str> = existing
        .trim()
        .split(',')
        .filter(|r| !r.is_empty())
        .collect();
    if !rules.contains(&APP_ID) {
        rules.push(APP_ID);
    }
    let count = rules.len().to_string();
    let list = rules.join(",");
    let entries = [
        (APP_ID, "Description", KWIN_RULE_NAME),
        // On Wayland the window class is the application ID; 1 = exact match.
        (APP_ID, "wmclass", APP_ID),
        (APP_ID, "wmclassmatch", "1"),
        // 4 = Remember: KWin stores the value when the window closes.
        (APP_ID, "positionrule", "4"),
        ("General", "count", &count),
        ("General", "rules", &list),
    ];
    for (group, key, value) in entries {
        let written = config(&[
            "kwriteconfig6",
            "--file",
            "kwinrulesrc",
            "--group",
            group,
            "--key",
            key,
            value,
        ]);
        if !written.is_some_and(|o| o.status.success()) {
            eprintln!("Installed, but could not write the KWin window rule.");
            return false;
        }
    }
    // Size is the app's job; remove the size rule written by earlier versions.
    let _ = config(&[
        "kwriteconfig6",
        "--file",
        "kwinrulesrc",
        "--group",
        APP_ID,
        "--key",
        "sizerule",
        "--delete",
    ]);
    // Apply now; otherwise KWin picks the rule up at the next login.
    let _ = config(&["qdbus6", "org.kde.KWin", "/KWin", "reconfigure"]);
    true
}

fn refresh_cache(program: &str, arguments: &[&std::ffi::OsStr]) {
    match Command::new(program).args(arguments).output() {
        Ok(output) if !output.status.success() => {
            eprintln!("Installed, but {program} could not refresh the application cache.");
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("Installed, but could not run {program}: {error}");
        }
        _ => {}
    }
}

fn desktop_entry(binary: &Path, icon: &Path) -> Result<String, Box<dyn Error>> {
    let path = path_string(binary)?;
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '=' | '%'))
    {
        return Err("install path contains a character unsupported by desktop launchers".into());
    }
    // Desktop-entry string escaping is applied before Exec quoting (not a shell).
    let mut executable = String::from("\"");
    for character in path.chars() {
        match character {
            '\\' => executable.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                executable.push_str("\\\\");
                executable.push(character);
            }
            _ => executable.push(character),
        }
    }
    executable.push('"');
    // Absolute icon paths work without rebuilding the desktop's icon-theme cache.
    // Icon is a desktop-entry string, not an Exec argument: don't add quotes.
    let icon_path = path_string(icon)?;
    if icon_path.chars().any(char::is_control) {
        return Err("icon path contains unsupported control characters".into());
    }
    let icon_path = icon_path.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name=YouTube\n\
         Comment=Watch YouTube in a lightweight dedicated player\n\
         Exec={executable}\n\
         Icon={icon_path}\n\
         Terminal=false\n\
         Categories=AudioVideo;Video;Player;\n\
         Keywords=YouTube;Video;Player;\n\
         StartupNotify=true\n\
         StartupWMClass={APP_ID}\n"
    ))
}
