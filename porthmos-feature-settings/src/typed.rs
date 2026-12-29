//! Text the user typed that must never reach a log.

#[derive(Clone, Default)]
pub struct Typed(String);

impl Typed {
    pub fn new(text: String) -> Typed {
        Typed(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(<redacted>)")
    }
}
