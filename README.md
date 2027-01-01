# porthmos-monitor

Reads the state of a server without installing anything on it.

| Crate | What it is |
| --- | --- |
| [porthmos-monitor](porthmos-monitor) | the scripts to run on a server and the parsers for their output |

It depends on [porthmos-common](https://github.com/Tolmon/porthmos-common) for the shared error shape. It is developed for [Porthmos](https://github.com/Tolmon/porthmos) and is not on crates.io yet.

Depend on it by tag:

```toml
porthmos-monitor = { git = "https://github.com/Tolmon/porthmos-monitor", tag = "v0.14.0" }
```

To work on it together with the desktop, run `scripts/link-monitor.sh <path-to-this-checkout>` in the desktop repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
