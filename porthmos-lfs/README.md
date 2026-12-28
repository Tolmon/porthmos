# porthmos-lfs

The local disk backend for [porthmos-vfs](https://github.com/Tolmon/porthmos-vfs/tree/main/porthmos-vfs): `LocalFs` implements its `FileSystem` trait on Linux, macOS and Windows.

It reports permissions, owner and group names and free space, explains "file in use" errors, and lists the drives on Windows.

## Minimum Rust version

1.89

## License

MIT
