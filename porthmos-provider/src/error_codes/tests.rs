use porthmos_error::Error;

use crate::{AddressError, ErrorKind, ProviderError, SignInError};

fn parts(error: impl Into<Error>) -> (String, Option<String>) {
    let error = error.into();
    (error.code.into_owned(), error.cause)
}

#[test]
fn each_provider_error_kind_has_its_own_code_and_keeps_the_text() {
    let cases = [
        (ErrorKind::Auth, "provider.auth"),
        (ErrorKind::RateLimited { retry_after: None }, "provider.rate_limited"),
        (ErrorKind::UsageLimit, "provider.usage_limit"),
        (ErrorKind::NotEligible, "provider.not_eligible"),
        (ErrorKind::Overloaded, "provider.overloaded"),
        (ErrorKind::InvalidRequest, "provider.invalid_request"),
        (ErrorKind::ContextTooLong, "provider.context_too_long"),
        (ErrorKind::Network, "provider.network"),
        (ErrorKind::Timeout, "provider.timeout"),
        (ErrorKind::Protocol, "provider.protocol"),
        (ErrorKind::Cancelled, "provider.cancelled"),
        (ErrorKind::Blocked, "provider.blocked"),
    ];
    for (kind, code) in cases {
        let error = ProviderError::new(kind, Some(500), "boom");
        let text = error.to_string();
        assert_eq!(parts(error), (code.to_string(), Some(text)));
    }
}

#[test]
fn address_and_sign_in_errors_have_codes() {
    let addresses = [
        (AddressError::Invalid, "address.invalid"),
        (AddressError::Scheme, "address.scheme"),
        (AddressError::PlainHttp, "address.plain_http"),
        (AddressError::Credentials, "address.credentials"),
        (AddressError::QueryOrFragment, "address.query_or_fragment"),
    ];
    for (error, code) in addresses {
        assert_eq!(parts(error), (code.to_string(), None));
    }
    let sign_ins = [
        (SignInError::Denied, "sign_in.denied"),
        (SignInError::PlanNotAllowed, "sign_in.plan_not_allowed"),
        (SignInError::TimedOut, "sign_in.timed_out"),
        (SignInError::Incomplete, "sign_in.incomplete"),
        (SignInError::Network, "sign_in.network"),
    ];
    for (error, code) in sign_ins {
        assert_eq!(parts(error), (code.to_string(), None));
    }
    assert_eq!(parts(SignInError::Rejected("no".into())), ("sign_in.rejected".to_string(), Some("no".to_string())));
}
