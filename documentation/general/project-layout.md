# Project layout

The repository is a Cargo workspace. The app's crates are at the root. The
libraries under `crates/libs/` are licensed MIT or Apache-2.0, not PolyForm, and
use no crate of the app:

- `crates/libs/`: `vfs`, `lfs`, `protocol`, `tls`, `ftp`, `webdav`, `s3`,
  `ssh`, `sftp`, `scp`, `keys`, `tunnel`, `term`, `ui`, and `harness`, which runs
  the sample blueprint against a container.

Crates shared with the Node come from the `porthmos-node` repository, all from
one commit or `shared-N` tag; CI fails when a newer tag exists.
`scripts/link-shared.sh` links a local checkout.


- `porthmos-vfs` — the virtual filesystem contract every protocol
  implements (`FileSystem`) and the shared file types.
- `porthmos-lfs` — the local file system as a `FileSystem`.
- `porthmos-ssh` — SSH connections (including hops through `ProxyJump`
  bastion hosts and connections through HTTP, SOCKS or command proxies), host
  keys, `~/.ssh/config` discovery and the `ssh` terminal hand-off, shared by the
  SFTP and SCP protocols.
- `porthmos-protocol` — the connection model: `Protocol`, the fields it asks
  for, its prompts, and what connecting gives (the file system and, where the
  server takes commands, an `Exec` from `porthmos-exec`). Its bridge to SSH is
  the `protocol` feature of `porthmos-ssh`.
- `porthmos-tls`, `porthmos-ftp`, `porthmos-webdav`, `porthmos-s3` — certificate
  trust and the protocols that need no SSH.
- `porthmos-sftp`, `porthmos-scp` — SFTP, and SCP for SSH servers without SFTP.
- `porthmos-core` — the UI-free engine: connections, listings, transfers,
  sync, folder comparison, editing, search, history, profiles, bookmarks,
  settings and import of connections from other programs. A frontend drives
  it by sending commands and receiving events. Each protocol is a cargo
  feature, all on by default, as is `keyring`.
- `porthmos-i18n` — the translations: the language files (`locales`) and the
  lookup. Feature crates use it directly; `porthmos-core` re-exports it as
  `porthmos_core::i18n`.
- `porthmos-kernel` — the plumbing every feature shares: `Message`, `Severity`,
  `SessionId`, the supervised task registry (`Tasks`, `Scope`) and `Reporter`.
  It depends on no other Porthmos crate and not on `iced`; `porthmos-core`
  re-exports it, and feature crates depend on it.
- `porthmos-storage` — where Porthmos keeps its files and the private-file
  writer (owner-only, atomic). It depends only on the kernel and
  `porthmos-vfs`; `porthmos-core` re-exports it as `porthmos_core::paths` and
  `porthmos_core::persist`.
- `porthmos-transfers` — the transfer engine: copy plans, name conflicts, the
  queue, the speed limit and the copy loop. It depends only on the kernel,
  `porthmos-vfs` and `porthmos-i18n`; `porthmos-core` re-exports it as
  `porthmos_core::transfer`.
- `porthmos-files` — file browsing without the engine or a UI: listing and
  sorting, previews, comparisons, the external editor rules, delete and
  properties wording and permission modes. `porthmos-core` re-exports it.
- `porthmos-connections` — connections without the engine or a UI: saved
  profiles and their labels, the connections tree and the system keyring
  secrets. `porthmos-core` re-exports it and still reads and writes
  `connections.toml`.
- `porthmos-server-tools` — the server tools without a UI, as a feature the
  engine runs: the monitor, listening ports, services, connectivity checks,
  containers and their files, Docker resources and logs.
- `porthmos-feature-settings`, `porthmos-feature-terminal`,
  `porthmos-feature-tunnels`, `porthmos-feature-plans` — the engine half of one feature each, used by
  `porthmos-gui`, which plugs the terminal and tunnels ones into the engine.
  The terminal crate also holds the launcher for an external terminal window
  and the model of the terminal drawer (tabs, pane layout, links, paste and
  search). The settings crate holds the colour schemes, `theme.toml`,
  `[gui.theme]`, installing a staged update, the headless update command and the
  update badge.
- `porthmos-feature-resources` — the engine half of the Resources page: it
  lists a server's containers, services, Node apps and routes, listening ports
  and certificates, says who owns them as far as that shows and compares the
  containers, ports and routes with a manifest, read only. Ports and certificates are read by the security score crate.
- `porthmos-feature-score` — the engine half of the Security score page: it
  checks a server's open ports, SSH settings, certificates and scheduled
  backups, read only.
- `porthmos-feature-node` — the engine half of the Porthmos Node page: it asks
  a server's Node what it can do, whether the server can run virtual machines
  for its recorded history and how its checks stand, and silences a check.
- `porthmos-feature-kubernetes` — the engine half of the Kubernetes page: the
  sealed kubeconfigs and the read-only `kubectl` commands.
- `porthmos-feature-ca` — the engine half of the Certificates page: your
  certificate authority, the certificates it issues and trusting it on a server.
- `porthmos-feature-hetzner` — the engine half of the Hetzner Cloud page: the
  sealed API token, the current prices and the one request that creates a server.
- `porthmos-agent` — the agent loop: turns, limits and the system prompt.
- `porthmos-provider` — the model services the agent can talk to.
- `porthmos-broker` — the tools the agent may use, the permission modes and the
  command checks. Everything the agent does on a server goes through it.
- `porthmos-redact` — removes secrets from text and keeps secret files out. Shared with the Node.
- `porthmos-audit` — the hash-chained audit log. Shared with the Node.
- `porthmos-monitor` — builds the monitoring, service, port, log and Docker
  commands and reads their output. It runs nothing itself. Shared with the Node.
- `porthmos-term` — the terminal emulator behind the terminals in the window.
- `porthmos-tunnel` — port forwarding.
- `porthmos-keys` — SSH key generation, import and `authorized_keys`.
- `porthmos-highlight` — syntax colouring for file previews.
- `porthmos-ui` — the design tokens of the window: colours, type scale, spacing
  and corner radii, and the bundled IBM Plex fonts.
- `porthmos-gui` — the window interface, built as the `porthmos-gui`
  binary. It drives the `porthmos-core` engine.
- `porthmos-update` — the release manifest, signatures and digests shared by
  the release tool and the updater. It and `porthmos-release`, the tool that
  packages, signs and verifies release assets, are shared with the Node;
  `scripts/release/porthmos-release.sh` runs the tool from the pinned commit.

Besides the crates:

- `installer/` — the Windows installer script and its build and check scripts.
- `scripts/install`, `scripts/release`, `scripts/icons` — the Linux and macOS
  install and uninstall scripts, the release helpers, and the icon builder.
- `assets/` — the icon and the screenshots used in the documentation.
- `config/` — `config.example.toml`, every setting with its default.
