# porthmos-vfs

An async file system contract that local and remote backends implement: one `FileSystem` trait, so a program can browse, search and copy files without knowing where they are.

It is built for interactive remote browsing:

- reads and writes start at an offset, so a transfer can resume;
- each backend states which file names it accepts (`NameRules`);
- search streams its results and can be cancelled;
- a backend reports free space when it can.

`VfsPath` is a `/`-separated path that does not depend on the operating system. The `testing` feature adds fake backends for your own tests.

The local disk backend is [porthmos-lfs](https://github.com/Tolmon/porthmos/tree/development/crates/libs/lfs).

## Minimum Rust version

1.89

## License

MIT OR Apache-2.0, at your option: see the `LICENSE-MIT` and `LICENSE-APACHE` files. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
