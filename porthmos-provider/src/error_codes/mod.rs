use porthmos_error::Error;

use crate::{AddressError, ErrorKind, ProviderError, SignInError};

impl From<ProviderError> for Error {
    fn from(error: ProviderError) -> Self {
        let code = match error.kind {
            ErrorKind::Auth => "provider.auth",
            ErrorKind::RateLimited { .. } => "provider.rate_limited",
            ErrorKind::UsageLimit => "provider.usage_limit",
            ErrorKind::NotEligible => "provider.not_eligible",
            ErrorKind::Overloaded => "provider.overloaded",
            ErrorKind::InvalidRequest => "provider.invalid_request",
            ErrorKind::ContextTooLong => "provider.context_too_long",
            ErrorKind::Network => "provider.network",
            ErrorKind::Timeout => "provider.timeout",
            ErrorKind::Protocol => "provider.protocol",
            ErrorKind::Cancelled => "provider.cancelled",
            ErrorKind::Blocked => "provider.blocked",
        };
        Error::new(code).cause(error)
    }
}

impl From<AddressError> for Error {
    fn from(error: AddressError) -> Self {
        Error::new(match error {
            AddressError::Invalid => "address.invalid",
            AddressError::Scheme => "address.scheme",
            AddressError::PlainHttp => "address.plain_http",
            AddressError::Credentials => "address.credentials",
            AddressError::QueryOrFragment => "address.query_or_fragment",
        })
    }
}

impl From<SignInError> for Error {
    fn from(error: SignInError) -> Self {
        Error::new(match error {
            SignInError::Rejected(reason) => return Error::new("sign_in.rejected").cause(reason),
            SignInError::Denied => "sign_in.denied",
            SignInError::PlanNotAllowed => "sign_in.plan_not_allowed",
            SignInError::TimedOut => "sign_in.timed_out",
            SignInError::Incomplete => "sign_in.incomplete",
            SignInError::Network => "sign_in.network",
        })
    }
}

#[cfg(test)]
mod tests;
