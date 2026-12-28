use std::{fs, path::Path};

/// How this copy of the program got onto the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOrigin {
    Installer,
    Package,
    Portable,
    /// No marker, and something else looks after it: a system folder, cargo, a read-only folder.
    Managed,
}

// Installers and packages ship `<program>.origin` beside the program; updates replace only the program.
fn marked(executable: &Path) -> Option<InstallOrigin> {
    let real = fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    match fs::read_to_string(real.with_extension("origin")).ok()?.trim() {
        "installer" => Some(InstallOrigin::Installer),
        "package" => Some(InstallOrigin::Package),
        _ => None,
    }
}

#[cfg(feature = "update")]
pub(crate) fn install_place(executable: &Path, home: Option<&Path>) -> porthmos_update::InstallPlace {
    if marked(executable) == Some(InstallOrigin::Package) {
        let reason = "it was installed from a package; update it with your package manager".to_string();
        return porthmos_update::InstallPlace::Managed { reason };
    }
    porthmos_update::install_place(executable, home)
}

fn origin_of(executable: &Path, home: Option<&Path>) -> InstallOrigin {
    if let Some(origin) = marked(executable) {
        return origin;
    }
    #[cfg(feature = "update")]
    if matches!(porthmos_update::install_place(executable, home), porthmos_update::InstallPlace::Managed { .. }) {
        return InstallOrigin::Managed;
    }
    #[cfg(not(feature = "update"))]
    let _ = home;
    InstallOrigin::Portable
}

/// The origin of the running program.
pub fn install_origin() -> InstallOrigin {
    std::env::current_exe()
        .map_or(InstallOrigin::Portable, |executable| origin_of(&executable, std::env::home_dir().as_deref()))
}

#[cfg(all(test, feature = "update"))]
mod tests;
