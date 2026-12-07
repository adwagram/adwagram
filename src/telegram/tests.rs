use async_channel::unbounded;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use crate::telegram::auth_flow::{
    normalize_authorization_state, tdlib_parameters_are_ready, TdlibParameters,
};
use crate::telegram::client::RuntimeClient;
use crate::telegram::receiver::handle_response;

#[test]
fn holds_login_requests_until_tdlib_is_initialized() {
    assert!(!tdlib_parameters_are_ready(
        "authorizationStateWaitTdlibParameters"
    ));
    assert!(!tdlib_parameters_are_ready(
        "authorizationStateWaitEncryptionKey"
    ));
    assert!(tdlib_parameters_are_ready(
        "authorizationStateWaitPhoneNumber"
    ));
    assert!(tdlib_parameters_are_ready(
        "authorizationStateWaitOtherDeviceConfirmation"
    ));
    assert!(!tdlib_parameters_are_ready("authorizationStateClosed"));
}

#[test]
fn normalizes_get_authorization_state_response_for_the_ui() {
    let (update, state) = normalize_authorization_state(json!({
        "@type": "authorizationStateWaitTdlibParameters"
    }));

    assert_eq!(
        state.as_deref(),
        Some("authorizationStateWaitTdlibParameters")
    );
    assert_eq!(
        update,
        json!({
            "@type": "updateAuthorizationState",
            "authorization_state": {
                "@type": "authorizationStateWaitTdlibParameters"
            }
        })
    );
}

#[test]
fn tdlib_parameters_include_explicit_test_and_database_keys() {
    let parameters = TdlibParameters {
        api_id: 1,
        api_hash: "test-hash".into(),
        database_directory: PathBuf::from("/tmp/adwagram-db"),
        files_directory: PathBuf::from("/tmp/adwagram-files"),
        system_language_code: "en".into(),
    }
    .request(false);

    assert_eq!(parameters["use_test_dc"].as_bool(), Some(false));
    assert_eq!(parameters["database_encryption_key"].as_str(), Some(""));
    assert_eq!(
        parameters["@extra"].as_str(),
        Some("adwagram-set-tdlib-parameters")
    );
    assert_eq!(parameters["api_id"].as_i64(), Some(1));
    assert_eq!(parameters["api_hash"].as_str(), Some("test-hash"));
    assert_eq!(parameters["system_language_code"].as_str(), Some("en"));
    assert_eq!(parameters["device_model"].as_str(), Some("Desktop"));
    assert_eq!(parameters["application_version"].as_str(), Some("0.1.0"));
    assert!(parameters.get("parameters").is_none());

    let legacy_parameters = TdlibParameters {
        api_id: 1,
        api_hash: "test-hash".into(),
        database_directory: PathBuf::from("/tmp/adwagram-db"),
        files_directory: PathBuf::from("/tmp/adwagram-files"),
        system_language_code: "en".into(),
    }
    .request(true);
    assert_eq!(legacy_parameters["parameters"]["api_id"].as_i64(), Some(1));
    assert_eq!(
        legacy_parameters["@extra"].as_str(),
        Some("adwagram-set-tdlib-parameters")
    );
}

#[test]
fn forwards_correlated_tdlib_errors_to_the_update_channel() {
    let (updates, receiver) = unbounded();
    let mut clients = HashMap::from([(
        7,
        RuntimeClient {
            parameters: TdlibParameters {
                api_id: 1,
                api_hash: "test-hash".into(),
                database_directory: PathBuf::from("/tmp/adwagram-db"),
                files_directory: PathBuf::from("/tmp/adwagram-files"),
                system_language_code: "en".into(),
            },
            updates,
            pending_requests: VecDeque::new(),
            parameters_sent: true,
            legacy_parameters_tried: false,
            initialized: true,
        },
    )]);
    let error = json!({
        "@type": "error",
        "@extra": "adwagram-history:42:3:8",
        "code": 400,
        "message": "Invalid history request"
    });

    assert!(!handle_response(7, error.clone(), &mut clients));
    assert_eq!(
        receiver
            .try_recv()
            .expect("error update should be forwarded"),
        error
    );
}
