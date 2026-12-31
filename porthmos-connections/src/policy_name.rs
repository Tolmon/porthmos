//! The name of an agent policy, as a profile carries it.

pub const MAX_POLICY_NAME_CHARS: usize = 40;

pub fn policy_name(text: &str) -> Option<String> {
    let name = text.trim();
    let fits = !name.is_empty() && name.chars().count() <= MAX_POLICY_NAME_CHARS;
    (fits && !name.chars().any(char::is_control)).then(|| name.to_string())
}
