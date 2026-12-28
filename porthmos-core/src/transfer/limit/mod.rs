use crate::i18n;

pub use porthmos_transfers::limit::{MAX_CHUNK, SpeedLimit};

pub fn parse_speed_limit(text: &str) -> Result<Option<u64>, String> {
    let shown = text.trim();
    let lowered = shown.to_lowercase();
    if matches!(lowered.as_str(), "" | "off" | "none" | "no") {
        return Ok(None);
    }
    let invalid = || i18n::text_with("limit.invalid", &[("shown", shown)]);
    let too_small = || i18n::text_with("limit.too_small", &[("shown", shown)]);
    let too_large = || i18n::text_with("limit.too_large", &[("shown", shown)]);

    let rest = lowered.strip_suffix("/s").unwrap_or(&lowered).trim_end();
    let rest = rest.strip_suffix('b').unwrap_or(rest);
    let rest = match rest.strip_suffix('i') {
        Some(before) if before.ends_with(['k', 'm', 'g']) => before,
        _ => rest,
    };
    let (number, shift) = match rest.chars().last() {
        Some('k') => (&rest[..rest.len() - 1], 10),
        Some('m') => (&rest[..rest.len() - 1], 20),
        Some('g') => (&rest[..rest.len() - 1], 30),
        _ => (rest, 0),
    };
    let number = number.trim();
    let well_formed = !number.is_empty()
        && number.chars().all(|character| character.is_ascii_digit() || character == '.')
        && number.matches('.').count() <= 1
        && number.chars().any(|character| character.is_ascii_digit());
    if !well_formed {
        return Err(invalid());
    }
    if !number.contains('.') {
        let whole = number.parse::<u64>().map_err(|_| too_large())?;
        return match whole.checked_mul(1u64 << shift).ok_or_else(too_large)? {
            0 => Ok(None),
            bytes => Ok(Some(bytes)),
        };
    }
    let value = number.parse::<f64>().map_err(|_| invalid())? * (1u64 << shift) as f64;
    if !value.is_finite() || value >= u64::MAX as f64 {
        return Err(too_large());
    }
    match value.floor() as u64 {
        0 if value == 0.0 => Ok(None),
        0 => Err(too_small()),
        bytes => Ok(Some(bytes)),
    }
}

pub fn format_speed_limit(limit: Option<u64>) -> String {
    let Some(limit) = limit else {
        return "off".to_string();
    };
    for (shift, unit) in [(30, "G"), (20, "M"), (10, "k")] {
        let size = 1u64 << shift;
        if limit % size == 0 {
            return format!("{}{unit}", limit / size);
        }
    }
    limit.to_string()
}

pub fn speed_limit_note(limit: Option<u64>) -> Option<String> {
    limit.map(|_| i18n::text_with("limit.note", &[("limit", &format_speed_limit(limit))]))
}

#[cfg(test)]
mod tests;
