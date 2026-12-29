# porthmos-harness

Runs a blueprint twice against a throwaway Debian container over SSH: the first run must change something and the
second nothing. Needs Docker and `ssh-keygen`.

```sh
cargo run -p porthmos-harness                        # sample.toml
cargo run -p porthmos-harness -- my-blueprint.toml
cargo run -p porthmos-harness -- --vm debian-13-genericcloud-amd64.qcow2 my-blueprint.toml
```

A container has no systemd, so blueprints that manage services, a firewall or sshd need `--vm`: a copy of a
[Debian](https://cloud.debian.org/images/cloud/trixie/latest/) or
[Ubuntu](https://cloud-images.ubuntu.com/releases/26.04/release/) cloud image booted with KVM. It needs `/dev/kvm`,
`qemu-system-x86_64`, `qemu-img` and `genisoimage`. After the two runs a new SSH login must still work.

Every check and action of the file runs, without asking, inside the container. Commands are run by a normal user's
SSH session, so steps with `root = true` go through `sudo`. The container is removed afterwards; the image
`porthmos-harness:debian13` stays for the next run.

`sample.toml` is a copy of the one in `porthmos-blueprint`.

## License

MIT OR Apache-2.0.
