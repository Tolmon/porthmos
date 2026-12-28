use std::{fs, path::PathBuf};

use porthmos_update::InstallPlace;

use super::*;

fn installed(marker: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("porthmos-gui");
    fs::write(&executable, b"program").unwrap();
    if let Some(marker) = marker {
        fs::write(dir.path().join("porthmos-gui.origin"), marker).unwrap();
    }
    (dir, executable)
}

#[test]
fn the_marker_beside_the_program_names_its_origin() {
    for (marker, origin) in [
        (Some("installer\r\n"), InstallOrigin::Installer),
        (Some("package\n"), InstallOrigin::Package),
        (Some("something else"), InstallOrigin::Portable),
        (None, InstallOrigin::Portable),
    ] {
        let (_dir, executable) = installed(marker);

        assert_eq!(origin_of(&executable, None), origin, "{marker:?}");
    }
}

#[test]
fn an_unmarked_copy_that_cannot_replace_itself_is_managed() {
    let (dir, _) = installed(None);
    let cargo_bin = dir.path().join(".cargo").join("bin");
    fs::create_dir_all(&cargo_bin).unwrap();
    fs::write(cargo_bin.join("porthmos-gui"), b"program").unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();

    assert_eq!(origin_of(&cargo_bin.join("porthmos-gui"), Some(&home)), InstallOrigin::Managed);
}

#[test]
fn a_package_copy_is_managed_even_in_a_writable_folder() {
    let (_dir, executable) = installed(Some("package"));

    assert!(matches!(install_place(&executable, None), InstallPlace::Managed { .. }));
}

#[test]
fn an_installer_copy_updates_itself() {
    let (_dir, executable) = installed(Some("installer"));

    assert!(matches!(install_place(&executable, None), InstallPlace::Updatable { .. }));
}

#[cfg(unix)]
#[test]
fn a_link_to_the_program_reads_the_marker_beside_the_program() {
    let (dir, executable) = installed(Some("installer"));
    let link = dir.path().join("links");
    fs::create_dir(&link).unwrap();
    std::os::unix::fs::symlink(&executable, link.join("porthmos-gui")).unwrap();

    assert_eq!(origin_of(&link.join("porthmos-gui"), None), InstallOrigin::Installer);
}
