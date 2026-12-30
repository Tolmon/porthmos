/// The longest key file name, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// What [`name_problem`] found wrong with a key file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameProblem {
    /// The name is empty.
    Empty,
    /// The name is longer than 64 characters.
    TooLong,
    /// A character other than ASCII letters, digits, `_`, `-` and `.`.
    BadCharacter,
    /// The name starts with `.` or `-`.
    BadStart,
    /// The name ends in `.pub`, which is what the public key file gets.
    EndsInPub,
}

/// Checks a key file name. `None` means it can be used.
pub fn name_problem(name: &str) -> Option<NameProblem> {
    if name.is_empty() {
        return Some(NameProblem::Empty);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Some(NameProblem::TooLong);
    }
    if !name.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')) {
        return Some(NameProblem::BadCharacter);
    }
    if name.starts_with(['.', '-']) {
        return Some(NameProblem::BadStart);
    }
    name.ends_with(".pub").then_some(NameProblem::EndsInPub)
}

#[cfg(test)]
mod tests;
