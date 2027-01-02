use super::*;

#[test]
fn io_not_found_maps_to_the_not_found_kind() {
    let error = ProtocolError::from(std::io::Error::from(std::io::ErrorKind::NotFound));
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

#[test]
fn io_permission_denied_maps_to_the_permission_denied_kind() {
    let error = ProtocolError::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

#[test]
fn display_is_the_underlying_message_so_user_text_does_not_change() {
    let error = ProtocolError::new(ErrorKind::Other, "No such file");
    assert_eq!(error.to_string(), "No such file");
}

#[test]
fn io_errors_about_what_is_already_there_keep_their_kind() {
    for (io, kind) in [
        (std::io::ErrorKind::AlreadyExists, ErrorKind::AlreadyExists),
        (std::io::ErrorKind::DirectoryNotEmpty, ErrorKind::NotEmpty),
        (std::io::ErrorKind::IsADirectory, ErrorKind::IsADirectory),
    ] {
        assert_eq!(ProtocolError::from(std::io::Error::from(io)).kind(), kind);
    }
}

#[test]
fn the_cause_is_any_standard_error_and_can_be_downcast() {
    let error = ProtocolError::new(ErrorKind::Connect, std::io::Error::from(std::io::ErrorKind::ConnectionRefused));

    let cause = std::error::Error::source(&error).and_then(|cause| cause.downcast_ref::<std::io::Error>());

    assert_eq!(cause.map(std::io::Error::kind), Some(std::io::ErrorKind::ConnectionRefused));
}
