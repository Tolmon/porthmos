// Unix only: a folder that cannot be moved is how the failure is provoked.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use porthmos_core::{ConfigMigration, Paths};

fn paths_with_config_home(config_home: &Path) -> Paths {
    Paths::resolve(Some(config_home.as_os_str().to_owned()), Some(config_home.join("state").into_os_string()), None)
        .unwrap()
}

fn saved_connections(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let file = dir.join("connections.toml");
    fs::write(&file, "[[connections]]\nname = \"work\"\n").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    file
}

#[test]
fn a_failed_move_is_reported_and_leaves_an_empty_new_config() {
    let home = tempfile::tempdir().unwrap();
    let config_home = home.path().join("config");
    let paths = paths_with_config_home(&config_home);
    let old = config_home.join("termconnect");
    let old_file = saved_connections(&old);
    fs::set_permissions(&config_home, fs::Permissions::from_mode(0o500)).unwrap();
    if fs::create_dir(config_home.join("probe")).is_ok() {
        return;
    }

    let outcome = paths.migrate_legacy_config();
    fs::set_permissions(&config_home, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(matches!(&outcome, ConfigMigration::Failed { from, .. } if *from == old));
    assert!(old_file.exists());
    assert!(!paths.config_dir.exists());
    let (settings, warnings) = super::load(&paths).unwrap();
    assert_eq!(settings, porthmos_core::config::Settings::default());
    assert!(warnings.is_empty());
}
