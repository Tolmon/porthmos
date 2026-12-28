use crate::i18n;

pub use porthmos_transfers::names::Renamed;

pub fn renamed_notice(renamed: &[Renamed]) -> String {
    let count = renamed.len();
    let example = renamed
        .first()
        .map(|renamed| i18n::text_with("transfer.renamed_example", &[("from", &renamed.from), ("to", &renamed.to)]))
        .unwrap_or_default();
    i18n::plural_with("transfer.renamed", count, &[("example", &example)])
}

#[cfg(test)]
mod tests;
