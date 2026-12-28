# porthmos-vfs

An async file system contract for local and remote backends, and the local disk backend.

| Crate | What it is |
| --- | --- |
| [porthmos-vfs](porthmos-vfs) | the `FileSystem` trait every backend implements |
| [porthmos-lfs](porthmos-lfs) | the local disk backend |

Neither depends on any other Porthmos crate. They are developed for [Porthmos](https://github.com/Tolmon/porthmos) and are not on crates.io yet.

Depend on it by tag:

```toml
porthmos-vfs = { git = "https://github.com/Tolmon/porthmos-vfs", tag = "v0.1.0" }
```

To work on it together with the desktop, run `scripts/link-vfs.sh <path-to-this-checkout>` in the desktop repository.
