# porthmos-lfs

The local disk backend for [porthmos-vfs](https://github.com/Tolmon/porthmos/tree/development/crates/libs/vfs): `LocalFs` implements its `FileSystem` trait on Linux, macOS and Windows.

It reports permissions, owner and group names and free space, explains "file in use" errors, and lists the drives on Windows.

## Minimum Rust version

1.89

## License

MIT OR Apache-2.0, at your option: see the `LICENSE-MIT` and `LICENSE-APACHE` files. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
