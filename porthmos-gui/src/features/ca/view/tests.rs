use std::time::Duration;

use super::*;

#[test]
fn an_expired_certificate_has_no_time_left() {
    let now = SystemTime::now();
    let mut certificate = IssuedCertificate { serial: 1, roles: Vec::new(), expires: now + Duration::from_secs(3660) };
    assert!(time_left(&certificate, now).is_some_and(|left| left.contains('1')));
    certificate.expires = now - Duration::from_secs(1);
    assert_eq!(time_left(&certificate, now), None);
}
