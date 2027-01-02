# porthmos-ssh

SSH connections over [`russh`](https://crates.io/crates/russh): jump hosts, SOCKS, HTTP and command proxies, agent, key and password authentication, `known_hosts` checks, a subset of `ssh_config`, askpass, and exec, shell and forwarding channels.

A target with the `certificate_file` option logs in with its `identity_file` key and that OpenSSH user certificate, and with no other key. An expired or not yet valid certificate fails before anything is contacted, and one a server refused is not offered to it again, so that OpenSSH's `PerSourcePenalties` does not block the address. The key must have no passphrase. `try_shell_command` passes the certificate to the system `ssh` after the same date checks (a passphrase is fine there); `shell_command`, which can't report an error, then offers no key. The system `ssh` may still try the plain key after a refused certificate. `test_certificate_login` checks that a server takes a certificate, so that a change to the authorities it trusts, such as the `ssh-ca` blueprint of porthmos-common, can be undone if it does not.

It has its own `Target` and `Prompter`, reports errors and forwards ports through the types of `porthmos-vfs`, and implements the `Exec` trait of `porthmos-exec`.

## License

MIT OR Apache-2.0, at your option: see the `LICENSE-MIT` and `LICENSE-APACHE` files. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
