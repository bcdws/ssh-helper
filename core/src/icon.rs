//! Windows remembers a program's icon by its path, and an update keeps the
//! path: the taskbar would go on showing the icon of the version before.

use std::path::{Path, PathBuf};

const APP: &str = "SSH Helper";

/// The program this core belongs to, and the shortcuts the installer makes.
/// `core` is `<app>/nsh/assets/bin/ssh-core.exe`.
fn shown(core: &Path, start_menu: Option<PathBuf>, home: Option<PathBuf>) -> Vec<PathBuf> {
    let app = core.ancestors().nth(4).map(|dir| dir.join(format!("{APP}.exe")));
    let link = |dir: PathBuf| dir.join(format!("{APP}.lnk"));
    let links = [start_menu.map(|dir| link(dir.join("Microsoft/Windows/Start Menu/Programs"))), home.map(|dir| link(dir.join("Desktop")))];
    [app].into_iter().chain(links).flatten().filter(|path| path.is_file()).collect()
}

/// Have the taskbar and the desktop read the icon again.
#[cfg(windows)]
pub fn refresh() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHCNE_UPDATEITEM, SHCNF_FLUSH, SHCNF_PATHW, SHChangeNotify};
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let Ok(core) = std::env::current_exe() else { return };
    for path in shown(&core, folder("APPDATA"), folder("USERPROFILE")) {
        // With `/` in it the shell does not know the path.
        let text: Vec<u16> = path.components().collect::<PathBuf>().as_os_str().encode_wide().chain([0]).collect();
        unsafe { SHChangeNotify(SHCNE_UPDATEITEM as i32, SHCNF_PATHW | SHCNF_FLUSH, text.as_ptr().cast(), std::ptr::null()) };
    }
}

#[cfg(not(windows))]
pub fn refresh() {
    let _ = shown;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_program_and_its_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let file = |path: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let core = file("app/nsh/assets/bin/ssh-core.exe");
        let (roaming, home) = (Some(dir.path().join("roaming")), Some(dir.path().join("home")));
        assert_eq!(shown(&core, roaming.clone(), None), Vec::<PathBuf>::new());
        let app = file("app/SSH Helper.exe");
        let link = file("roaming/Microsoft/Windows/Start Menu/Programs/SSH Helper.lnk");
        assert_eq!(shown(&core, roaming.clone(), home.clone()), [app.clone(), link.clone()]);
        let desktop = file("home/Desktop/SSH Helper.lnk");
        assert_eq!(shown(&core, roaming, home), [app, link, desktop]);
    }
}
