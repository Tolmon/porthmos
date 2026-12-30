# porthmos-vfs

An async file system contract for local and remote backends, and the local disk backend.

| Crate | What it is |
| --- | --- |
| [porthmos-vfs](porthmos-vfs) | the `FileSystem` trait every backend implements |
| [porthmos-lfs](porthmos-lfs) | the local disk backend |

Neither depends on any other Porthmos crate. They are developed for [Porthmos](https://github.com/Tolmon/porthmos) and are not on crates.io yet.

Depend on it by tag:

```toml
porthmos-vfs = { git = "https://github.com/Tolmon/porthmos-vfs", tag = "v0.4.0" }
```

To work on it together with the desktop, run `scripts/link-vfs.sh <path-to-this-checkout>` in the desktop repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
