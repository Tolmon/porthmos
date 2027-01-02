# porthmos-tunnel

Local, remote and dynamic (SOCKS5) port forwarding over an existing connection, such as an SSH session, with live statistics, a connection limit and an explicit opt-in for listening beyond loopback.

The crate does not open the connection itself. It forwards over anything that implements `PortForwarder`: `connect` for local and dynamic tunnels, and `listen` as well for remote ones. The trait comes from `porthmos-vfs` and is re-exported here.

```rust
use porthmos_tunnel::{Kind, TunnelSpec};

let kind = Kind::Local { listen: "127.0.0.1:5432".parse()?, target: "db.internal:5432".parse()? };
let spec = TunnelSpec::new(kind);
spec.validate()?;
# Ok::<(), porthmos_tunnel::SpecError>(())
```

`RunningTunnel::start(&spec, forwarder)` runs it on the current Tokio runtime, `stats()` reads the counters and `stop()` closes it.

[`examples/russh_forward.rs`](https://github.com/Tolmon/porthmos/blob/development/crates/libs/tunnel/examples/russh_forward.rs) implements `PortForwarder` on a [`russh`](https://crates.io/crates/russh) connection and runs a local tunnel.

## Security notes

- A listener off loopback is refused unless `allow_external` is set. The SOCKS proxy asks for no password, so anyone who can reach the listener can use it.
- At most `max_connections` (256 by default) are carried at once; further ones are closed.

## Minimum Rust version

1.89.

## License

MIT OR Apache-2.0, at your option: see the `LICENSE-MIT` and `LICENSE-APACHE` files. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
