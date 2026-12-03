use super::AccountManager;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn persists_profiles_active_selection_and_isolated_directories() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after UNIX epoch")
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "adwagram-accounts-test-{}-{unique}",
        std::process::id()
    ));
    let data_directory = root.join("data");
    let cache_directory = root.join("cache");

    let mut manager = AccountManager::open_at(data_directory.clone(), cache_directory.clone())
        .expect("account store should open");
    let first = manager
        .create_account()
        .expect("first account should be created");
    let second = manager
        .create_account()
        .expect("second account should be created");
    manager
        .update_identity(
            &first.id,
            Some("Ada Lovelace".to_owned()),
            Some("ada".to_owned()),
            Some("+390000000000".to_owned()),
        )
        .expect("account identity should be saved");
    manager
        .set_active(&second.id)
        .expect("second account should become active");
    manager
        .remove_account(&second.id)
        .expect("second account should be removed");
    let replacement = manager
        .create_account()
        .expect("replacement account should be created");

    assert_eq!(replacement.id, "account_3");
    assert_eq!(manager.active_id(), Some(first.id.as_str()));
    assert_eq!(
        manager.directories(&first.id).expect("first paths"),
        (
            data_directory.join(&first.id),
            cache_directory.join(&first.id)
        )
    );
    assert_ne!(
        manager.directories(&first.id).expect("first paths"),
        manager
            .directories(&replacement.id)
            .expect("replacement paths")
    );

    let mut reopened =
        AccountManager::open_at(data_directory, cache_directory).expect("account store reload");
    assert_eq!(reopened.profiles().len(), 2);
    assert_eq!(reopened.active_id(), Some(first.id.as_str()));
    assert_eq!(reopened.profiles()[0].display_name, "Ada Lovelace");
    assert_eq!(reopened.profiles()[0].username.as_deref(), Some("ada"));
    assert_eq!(
        reopened.profiles()[0].phone_number.as_deref(),
        Some("+390000000000")
    );
    assert_eq!(
        reopened
            .create_account()
            .expect("next account number should persist")
            .id,
        "account_4"
    );

    fs::remove_dir_all(&root).expect("temporary account data should be removed");
}

#[test]
fn does_not_reuse_ids_with_leftover_tdlib_directories() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after UNIX epoch")
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "adwagram-account-directory-test-{}-{unique}",
        std::process::id()
    ));
    let data_directory = root.join("data");
    let cache_directory = root.join("cache");
    fs::create_dir_all(data_directory.join("account_8"))
        .expect("leftover TDLib directory should be created");

    let mut manager = AccountManager::open_at(data_directory.clone(), cache_directory.clone())
        .expect("account store should open");
    let account = manager
        .create_account()
        .expect("new account should be created");

    assert_eq!(account.id, "account_9");
    assert_eq!(
        manager.directories(&account.id).expect("account paths"),
        (
            data_directory.join(&account.id),
            cache_directory.join(&account.id)
        )
    );
    fs::remove_dir_all(&root).expect("temporary account data should be removed");
}