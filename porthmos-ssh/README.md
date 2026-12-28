# porthmos-ssh

SSH connections over [`russh`](https://crates.io/crates/russh): jump hosts, SOCKS, HTTP and command proxies, agent, key and password authentication, `known_hosts` checks, a subset of `ssh_config`, askpass, and exec, shell and forwarding channels.

It has its own `Target` and `Prompter`, reports errors and forwards ports through the types of `porthmos-vfs`, and implements the `Exec` trait of `porthmos-exec`.

## License

MIT OR Apache-2.0, at your option: see the `LICENSE-MIT` and `LICENSE-APACHE` files. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
