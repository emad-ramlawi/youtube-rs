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
    Ok(())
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
