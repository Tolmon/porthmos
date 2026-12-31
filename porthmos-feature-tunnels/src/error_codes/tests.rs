use crate::SpecError;
use porthmos_error::Error;

use crate::TunnelsError;

#[test]
fn tunnel_errors_have_codes() {
    assert_eq!(Error::from(TunnelsError::Duplicate).code, "tunnels.duplicate");
    assert_eq!(Error::from(TunnelsError::Protected).code, "tunnels.protected");
    let invalid = Error::from(TunnelsError::Invalid(SpecError::BadPort));
    assert_eq!((&*invalid.code, invalid.cause.as_deref()), ("tunnels.invalid", Some("BadPort")));
}
