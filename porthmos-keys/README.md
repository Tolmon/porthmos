# porthmos-keys

SSH key files on disk, `authorized_keys` editing and PuTTY import, as a thin layer over [`ssh-key`](https://crates.io/crates/ssh-key).

- Generate Ed25519 and RSA keys, with or without a passphrase.
- Convert PuTTY `.ppk` files to OpenSSH format.
- List the key pairs in a folder and save new ones without overwriting anything.
- Add, list and remove keys in the text of an `authorized_keys` file.

On Unix, saved private keys get mode `0600`, public keys `0644` and a newly created folder `0700`.

```rust
use porthmos_keys::{KeyKind, authorized, generate};

let key = generate(KeyKind::Ed25519, "me@laptop", None)?;

let file = authorized::add("", &key.public_line)?.expect("the file was empty");
assert_eq!(authorized::entries(&file)[0].fingerprint, key.fingerprint);

let (file, removed) = authorized::remove(&file, &key.fingerprint);
assert_eq!((file.as_str(), removed), ("", 1));
# Ok::<(), porthmos_keys::KeyError>(())
```

## License

MIT OR Apache-2.0, at your option: see the `LICENSE-MIT` and `LICENSE-APACHE` files. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
