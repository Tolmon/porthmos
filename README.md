# porthmos-access

The access layer of [Porthmos](https://github.com/Tolmon/porthmos): SSH connections (`porthmos-ssh`), SSH keys and `authorized_keys` files (`porthmos-keys`) and port forwarding (`porthmos-tunnel`). `porthmos-ssh` and `porthmos-tunnel` depend on `porthmos-vfs`; `porthmos-keys` depends on no Porthmos crate.

[`porthmos-harness`](porthmos-harness/README.md) runs a blueprint against a throwaway Debian container. Not published.

Depend on it by tag:

```toml
porthmos-ssh = { git = "https://github.com/Tolmon/porthmos-access", tag = "v0.1.0" }
```

To work on it together with the desktop, run `scripts/link-access.sh <path-to-this-checkout>` in the desktop repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
