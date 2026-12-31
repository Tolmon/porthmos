//! What Porthmos updates from, and whom it trusts to say so.

use porthmos_update::{Channel, Product, PublicKey, Version, feed_release, parse_public_key};

pub const GUI: Product = Product::new("gui", "porthmos-gui");

const RELEASES: &str = "https://github.com/Tolmon/porthmos/releases/download";

/// release.yml reads this line to check a signed release against it before publishing; keep it on one line.
const TRUSTED_PUBLIC_KEYS: &[&str] = &["TmaQh9bUDCWVWseAmj/o7R0lMySIZVLspnTXEwD2l84="];

pub(crate) fn manifest_url(product: Product, running: &Version) -> String {
    format!("{RELEASES}/{}/latest.json", feed_release(product, Channel::of(running)))
}

pub(crate) fn trusted_keys() -> Vec<PublicKey> {
    TRUSTED_PUBLIC_KEYS.iter().map(|key| parse_public_key(key).expect("an embedded public key is invalid")).collect()
}

#[cfg(test)]
mod tests;
