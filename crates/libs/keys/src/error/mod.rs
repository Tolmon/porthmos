/// Why a key could not be read or made.
#[derive(Debug)]
#[non_exhaustive]
pub enum KeyError {
    /// A public key was given with a line break or another control character in it.
    NotOneLine,
    /// The text is not an OpenSSH public key.
    NotAPublicKey(ssh_key::Error),
    /// Generating, encrypting or encoding a key failed.
    Crypto(ssh_key::Error),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::NotOneLine => formatter.write_str("not a public key: it must be a single line"),
            KeyError::NotAPublicKey(err) => write!(formatter, "not a public key: {err}"),
            KeyError::Crypto(err) => write!(formatter, "{err}"),
        }
    }
}

impl std::error::Error for KeyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            KeyError::NotOneLine => None,
            KeyError::NotAPublicKey(err) | KeyError::Crypto(err) => Some(err),
        }
    }
}

impl From<ssh_key::Error> for KeyError {
    fn from(err: ssh_key::Error) -> Self {
        KeyError::Crypto(err)
    }
}
