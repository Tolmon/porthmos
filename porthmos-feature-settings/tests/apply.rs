use porthmos_core::{AppIdentity, Core, Paths, UpdateMode};
use porthmos_feature_settings::update::{ApplyOutcome, apply_staged_update};

#[tokio::test]
async fn apply_staged_update_with_nothing_staged_is_nothing_after_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::in_dir(root.path());
    let (core, _events) =
        Core::builder().without_keyring().paths(paths.clone()).local_home(root.path().to_path_buf()).start().unwrap();

    core.shutdown().await;

    assert_eq!(
        apply_staged_update(&paths, UpdateMode::Auto, &AppIdentity::new(porthmos_core::GUI, "0.1.0")),
        ApplyOutcome::Nothing
    );
}
