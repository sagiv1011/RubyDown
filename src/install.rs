//! Self-install, instead of an installer (Windows): the first run copies the program to
//! `%LOCALAPPDATA%\RubyDown`, adds a Start menu shortcut and continues from there. Updates then
//! replace that one file (see `updater.rs`). `--uninstall` undoes it, and keeps the user's files.

use std::path::{Path, PathBuf};

pub const EXE_NAME: &str = "RubyDown.exe";

pub fn install_dir() -> PathBuf {
    crate::config::local_dir()
}

/// A program started from a build folder (cargo) is a development copy and never installs itself.
pub fn is_dev_build(exe: &Path) -> bool {
    let text = exe.to_string_lossy().replace('\\', "/").to_lowercase();
    text.contains("/target/debug/") || text.contains("/target/release/")
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    norm(a) == norm(b)
}

/// True when this copy runs from somewhere else than the install folder.
pub fn needs_install(exe: &Path, dir: &Path) -> bool {
    !is_dev_build(exe) && exe.parent().is_some_and(|p| !same_folder(p, dir))
}

/// True on Windows for a copy that should install itself now.
pub fn should_install_now() -> bool {
    cfg!(windows)
        && std::env::var_os("RUBYDOWN_NO_INSTALL").is_none()
        && std::env::current_exe().is_ok_and(|exe| needs_install(&exe, &install_dir()))
}

/// Removes what an update or an earlier install left next to the program.
pub fn clean_leftovers() {
    if let Ok(exe) = std::env::current_exe() {
        for ext in ["old", "new", "copy"] {
            let _ = std::fs::remove_file(exe.with_extension(ext));
        }
    }
}

#[cfg(windows)]
fn shortcut_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    base.join(r"Microsoft\Windows\Start Menu\Programs").join("RubyDown.lnk")
}

/// PowerShell quoting: a single quoted string, quotes doubled.
fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(windows)]
fn create_shortcut_at(link: &Path, target: &Path) {
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut({link}); $s.TargetPath={exe}; $s.IconLocation={exe}; $s.Description='RubyDown'; $s.Save()",
        link = ps_quote(&link.to_string_lossy()),
        exe = ps_quote(&target.to_string_lossy()),
    );
    let _ = crate::engines::run_with_timeout(
        {
            let mut cmd = crate::engines::command("powershell");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
            cmd
        },
        std::time::Duration::from_secs(20),
    );
}

#[cfg(windows)]
fn create_shortcut(target: &Path) {
    create_shortcut_at(&shortcut_path(), target);
}

/// Copies this program to the install folder, adds the shortcut and starts the installed copy
/// with the same arguments. True when that copy was started, so this one should exit.
#[cfg(windows)]
pub fn install_and_relaunch(args: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let dir = install_dir();
    let target = dir.join(EXE_NAME);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let partial = target.with_extension("copy");
    if std::fs::copy(&exe, &partial).is_err() {
        return false;
    }
    // A running program cannot be overwritten, but it can be renamed
    let old = target.with_extension("old");
    let _ = std::fs::remove_file(&old);
    let moved_away = !target.exists() || std::fs::rename(&target, &old).is_ok();
    if !moved_away || std::fs::rename(&partial, &target).is_err() {
        let _ = std::fs::remove_file(&partial);
        return false;
    }
    create_shortcut(&target);
    crate::engines::command(&target).args(args.iter().skip(1)).spawn().is_ok()
}

/// Where the Python version (installed by its Inno Setup) lived: %LOCALAPPDATA%\Programs\RubyDown.
pub fn old_python_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    base.join("Programs").join("RubyDown")
}

/// True for the folder layout of the Python version (its uninstaller or the PyInstaller files).
/// Nothing else is ever deleted.
pub fn looks_like_python_install(dir: &Path) -> bool {
    dir.join("unins000.exe").is_file() || dir.join("_internal").is_dir()
}

/// Removes the folder of the Python version. Never the folder this program runs from.
/// True when the folder is gone.
pub fn remove_old_python_folder(old: &Path, running: &Path) -> bool {
    if !old.exists() {
        return true;
    }
    if running.starts_with(old) || !looks_like_python_install(old) {
        return false;
    }
    std::fs::remove_dir_all(old).is_ok()
}

/// A Start menu group folder is removed only when it holds nothing but shortcuts.
pub fn remove_shortcut_only_folder(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let all_links = entries
        .flatten()
        .all(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")));
    all_links && std::fs::remove_dir_all(dir).is_ok()
}

/// The Python version is replaced by this one: after it quits, its files, Start menu group and
/// "Apps" entry are removed, a desktop shortcut is pointed here, and a leftover startup entry goes.
/// Runs in the background and tries for a while, because the old program may still be closing.
#[cfg(windows)]
pub fn clean_old_python_install_later() {
    let old = old_python_dir();
    let Ok(running) = std::env::current_exe() else { return };
    if !old.exists() || running.starts_with(&old) || !looks_like_python_install(&old) {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..40 {
            if remove_old_python_folder(&old, &running) {
                finish_old_python_cleanup(&old, &running);
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
    });
}

#[cfg(windows)]
fn finish_old_python_cleanup(old: &Path, running: &Path) {
    use winreg::{RegKey, enums::{HKEY_CURRENT_USER, KEY_SET_VALUE}};
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    // The "Apps" entry, but only the one of the old folder
    let uninstall = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let entry = "{D8F9A4E2-5B3C-4E1D-9F6A-2C8B7E5D4A31}_is1";
    if let Ok(key) = hkcu.open_subkey(format!(r"{uninstall}\{entry}")) {
        let location: String = key.get_value("InstallLocation").unwrap_or_default();
        let norm = |t: &str| t.replace('\\', "/").trim_end_matches('/').to_lowercase();
        if norm(&location) == norm(&old.to_string_lossy()) {
            if let Ok(parent) = hkcu.open_subkey_with_flags(uninstall, KEY_SET_VALUE) {
                let _ = parent.delete_subkey_all(entry);
            }
        }
    }
    // A startup entry that still points into the old folder
    if let Ok(run) = hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_SET_VALUE) {
        let value: String = run.get_value("RubyDown").unwrap_or_default();
        if value.to_lowercase().contains(&old.to_string_lossy().to_lowercase()) {
            let _ = run.delete_value("RubyDown");
        }
    }
    let programs = shortcut_path().parent().map(Path::to_path_buf).unwrap_or_default();
    remove_shortcut_only_folder(&programs.join("RubyDown"));
    if let Some(profile) = dirs::desktop_dir() {
        let link = profile.join("RubyDown.lnk");
        if link.exists() {
            create_shortcut_at(&link, running);
        }
    }
}

#[cfg(not(windows))]
pub fn clean_old_python_install_later() {}

#[cfg(not(windows))]
pub fn install_and_relaunch(_args: &[String]) -> bool {
    false
}

/// `--uninstall`: removes the startup entry, the shortcut and the program, not the user's files.
#[cfg(windows)]
pub fn uninstall() {
    crate::config::set_autostart(false);
    let _ = std::fs::remove_file(shortcut_path());
    if let Ok(exe) = std::env::current_exe() {
        // The file is in use until this process ends, so a helper deletes it afterwards
        use std::os::windows::process::CommandExt;
        let mut cmd = crate::engines::command("cmd");
        cmd.raw_arg(format!("/C ping -n 4 127.0.0.1 >nul & del /F /Q \"{}\"", exe.display()));
        let _ = cmd.spawn();
    }
}

#[cfg(not(windows))]
pub fn uninstall() {
    crate::config::set_autostart(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_folders_never_install() {
        // forward slashes: they are separators on every system
        let dir = Path::new("C:/Users/a/AppData/Local/RubyDown");
        assert!(!needs_install(Path::new("D:/p/rust/target/release/rubydown.exe"), dir));
        assert!(needs_install(Path::new("D:/Downloads/RubyDown.exe"), dir));
        assert!(!needs_install(Path::new("c:/users/A/appdata/local/rubydown/RubyDown.exe"), dir));
    }

    #[test]
    fn only_the_python_install_is_removed() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("Programs").join("RubyDown");
        std::fs::create_dir_all(old.join("_internal")).unwrap();
        std::fs::write(old.join("RubyDown.exe"), "python").unwrap();
        let running = root.path().join("RubyDown").join("RubyDown.exe");
        assert!(looks_like_python_install(&old));
        // never the folder the running program is in
        assert!(!remove_old_python_folder(&old, &old.join("RubyDown.exe")));
        assert!(old.exists());
        assert!(remove_old_python_folder(&old, &running));
        assert!(!old.exists());
        assert!(remove_old_python_folder(&old, &running)); // already gone
        // a folder that is not the Python install is left alone
        let other = root.path().join("Other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("data.txt"), "x").unwrap();
        assert!(!remove_old_python_folder(&other, &running));
        assert!(other.join("data.txt").exists());
    }

    #[test]
    fn start_menu_folder_with_only_shortcuts_goes() {
        let root = tempfile::tempdir().unwrap();
        let group = root.path().join("RubyDown");
        std::fs::create_dir_all(&group).unwrap();
        std::fs::write(group.join("RubyDown.lnk"), "").unwrap();
        std::fs::write(group.join("Uninstall.LNK"), "").unwrap();
        assert!(remove_shortcut_only_folder(&group));
        assert!(!group.exists());
        let mixed = root.path().join("Mixed");
        std::fs::create_dir_all(&mixed).unwrap();
        std::fs::write(mixed.join("notes.txt"), "").unwrap();
        assert!(!remove_shortcut_only_folder(&mixed));
        assert!(mixed.exists());
    }

    #[test]
    fn powershell_strings_are_quoted() {
        assert_eq!(ps_quote(r"C:\Users\O'Brien\x"), r"'C:\Users\O''Brien\x'");
    }
}
