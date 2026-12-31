# porthmos-access

The access layer of [Porthmos](https://github.com/Tolmon/porthmos): SSH connections (`porthmos-ssh`), SSH keys and `authorized_keys` files (`porthmos-keys`), port forwarding (`porthmos-tunnel`) and the SFTP and SCP protocols (`porthmos-sftp`, `porthmos-scp`; FTP, WebDAV and S3 are in [porthmos-vfs](https://github.com/Tolmon/porthmos-vfs)). The `protocol` feature of `porthmos-ssh` connects it to `porthmos-protocol`. `porthmos-ssh` and `porthmos-tunnel` depend on `porthmos-vfs`; `porthmos-keys` depends on no Porthmos crate.

[`porthmos-harness`](porthmos-harness/README.md) runs a blueprint against a throwaway Debian container. Not published.

Depend on it by tag:

```toml
porthmos-ssh = { git = "https://github.com/Tolmon/porthmos-access", tag = "v0.17.0" }
```

To work on it together with the desktop, run `scripts/link-access.sh <path-to-this-checkout>` in the desktop repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions. SFTP, SCP and the protocol glue were written in the Porthmos desktop repository: the copies and history here are MIT OR Apache-2.0, relicensed by their author.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
