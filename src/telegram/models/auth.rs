use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthorizationStateKind {
    WaitTdlibParameters,
    WaitPhoneNumber,
    WaitCode,
    WaitPassword,
    Ready,
    LoggingOut,
    Closing,
    Closed,
    Other(String),
}

impl AuthorizationStateKind {
    pub fn from_tdlib_value(value: Option<&Value>) -> Option<Self> {
        let kind = value
            .and_then(|val| val.get("@type").or(Some(val)))
            .and_then(Value::as_str)?;
        Some(match kind {
            "authorizationStateWaitTdlibParameters" => Self::WaitTdlibParameters,
            "authorizationStateWaitPhoneNumber" => Self::WaitPhoneNumber,
            "authorizationStateWaitCode" => Self::WaitCode,
            "authorizationStateWaitPassword" => Self::WaitPassword,
            "authorizationStateReady" => Self::Ready,
            "authorizationStateLoggingOut" => Self::LoggingOut,
            "authorizationStateClosing" => Self::Closing,
            "authorizationStateClosed" => Self::Closed,
            other => Self::Other(other.to_owned()),
        })
    }
}