# porthmos-vfs

An async file system contract for local and remote backends, the local disk backend, and the protocols that need no SSH.

| Crate | What it is |
| --- | --- |
| [porthmos-vfs](porthmos-vfs) | the `FileSystem` trait every backend implements |
| [porthmos-lfs](porthmos-lfs) | the local disk backend |
| [porthmos-protocol](porthmos-protocol) | the connection model: a protocol, its form and prompts |
| [porthmos-tls](porthmos-tls) | certificate trust for the TLS protocols |
| [porthmos-ftp](porthmos-ftp) | FTP and FTPS |
| [porthmos-webdav](porthmos-webdav) | WebDAV |
| [porthmos-s3](porthmos-s3) | S3-compatible object storage |

Each is its own crate, so a build takes only what it names. SFTP and SCP are in [porthmos-access](https://github.com/Tolmon/porthmos-access). `porthmos-vfs` and `porthmos-lfs` depend on no other Porthmos repository; `porthmos-protocol`, and so TLS and the three protocols, use `porthmos-exec` and `porthmos-error` from [porthmos-common](https://github.com/Tolmon/porthmos-common). All are developed for [Porthmos](https://github.com/Tolmon/porthmos) and are not on crates.io yet.

Depend on it by tag:

```toml
porthmos-vfs = { git = "https://github.com/Tolmon/porthmos-vfs", tag = "v0.6.0" }
```

To work on it together with the desktop, run `scripts/link-vfs.sh <path-to-this-checkout>` in the desktop repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions. The protocol crates were written in the Porthmos desktop repository: the copies and history here are MIT OR Apache-2.0, relicensed by their author.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
