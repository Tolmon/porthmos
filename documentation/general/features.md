# Features

- **File panels** — the local filesystem and the active connection. One panel
  is shown at a time; `Ctrl+\` shows both side by side, and the window
  remembers the choice. Several connections can stay open at once and you
  switch between them with `Ctrl+N` or from the strip on the left. Entries show size, modification time, owner and link targets, and
  the remote panel shows free space.
- **Protocols** — SFTP and SCP (over SSH), FTP and FTPS, WebDAV, and S3 and
  S3-compatible stores (AWS, R2, MinIO, B2). SCP is for SSH servers without
  SFTP. SSH host keys go to `~/.ssh/known_hosts`. A new TLS certificate is
  shown to you and remembered in `known_certificates.toml` once you accept
  it; a certificate that has changed since is refused.
- **Go to a path** — type a folder path instead of clicking through. `~` is
  your home folder, a relative path starts from the folder you are in, and `..`
  goes up. Click the empty part of the path bar, or click a folder in the
  breadcrumbs to jump to it.
- **Saved connections** — host, port, username, identity file, start folder
  and optional password, alongside the hosts read from `~/.ssh/config`.
  Connections can be grouped and tagged, and the list can be filtered. "Test
  connection" tries a connection without opening it, and asks you the same
  question as connecting does when the server's host key is not known yet. Saved
  passwords and secrets go to the system keyring when there is one; without a
  keyring they are kept only until Porthmos quits.
- **Import connections** — bring saved sites in from FileZilla
  (`sitemanager.xml`), WinSCP (`WinSCP.ini`) or PuTTY (its saved sessions, or a
  `.reg` export). You see a table of what was found, tick the rows you want, and
  rows whose name already exists are marked and left alone. Passwords are never
  imported, so you type each one on first connect. A PuTTY or WinSCP session
  that connects through a SOCKS4, SOCKS5 or HTTP proxy comes in with that
  proxy and its user name (not its password, which you type in as well); other
  proxy types are left out and the row says so. Press the Import… button above
  the connection list, or choose "Import connections" in the command palette
  (`Ctrl+P`); Browse… opens a file chooser.
- **Jump hosts** — an SFTP or SCP connection can reach a server that is only
  reachable through one or more bastion hosts. Fill in the connection's "Jump
  host" (`[user@]host[:port]`, comma-separated for several hops, or `none` to
  switch it off), or set `ProxyJump` in `~/.ssh/config`. A saved connection with
  no jump host of its own uses the one of the `~/.ssh/config` entry with the same
  name, host and port. Every hop asks for its host key and password like a normal
  connection, and the terminal button passes the same chain to `ssh -J`.
- **Proxies** — an SFTP or SCP connection can go through an HTTP, SOCKS5 or
  SOCKS4 proxy, or through a command. Fill in the connection's "Proxy"
  (`http://host:port`, `socks5://host:port` or `socks4://host:port`; `none`
  means no proxy), or "Proxy command" (a command that connects its standard
  input and output to the server, such as `ssh -W %h:%p gate`), or set
  `ProxyCommand` in `~/.ssh/config`. A proxy that wants a login uses "Proxy
  user" and "Proxy password"; the password goes to the system keyring like the
  other saved secrets. SOCKS4 has no password. A proxy together with a jump
  host is used for the first connection only (to the first jump host). Setting
  both Proxy and Proxy command is refused. In a proxy command `%h`, `%p`, `%r`,
  `%n`, `%u`, `%%`, `%C`, `%d`, `%i`, `%j`, `%k`, `%L` and `%l` are filled in
  like OpenSSH does; a value that the shell could read as code is refused. The
  terminal button runs `ssh` with the same proxy through `nc` (the OpenBSD
  version, `netcat-openbsd`); it does not connect, instead of going around the
  proxy, when the proxy has a login or is combined with a jump host, or when
  `nc` is the wrong version. See [Proxies](configuration.md#proxies).
- **Reconnect** — off by default. With `[connection] reconnect = true` (also in
  Settings) a dropped connection is retried after 2, 5, 10, 20
  and 40 seconds and the remote panel returns to the folder it was in. It stops
  at once if a password is refused.
- **Background transfers** — copy and move, files or whole folders, queued
  and running in parallel. Transfers can be paused, reordered, cancelled and
  speed-limited. They are written to a `.part` file first. After a cancel or a
  dropped connection, copy the same file again and choose Resume to continue
  where it stopped. Unfinished transfers are saved (every few seconds while data
  moves) and come back after a restart or a crash, stopped and marked "Porthmos
  was closed before this finished"; retry them to continue from the saved byte
  count. A restored move also removes the source folders it emptied. A conflict dialog offers overwrite, skip, rename, resume or cancel,
  for one file or for all of them. Copies between this computer and an SFTP
  or SCP connection keep the file permissions (for example a script stays
  executable); other protocols have no permissions to keep, and a warning says
  so.
- **Folder sync** — compare a local and a remote folder by time or size, one
  way or both ways, review the differences, and run only the ones you tick.
  A one-way sync can also mirror: files and folders that are missing from the
  source are listed as `Delete` rows, none ticked by default, and a confirmation
  names how many files and folders will go. A mirror of an empty source is
  skipped.
  A folder that exists on one side only and is empty is listed as "new empty
  folder" and is created too; a chain of empty folders appears as its innermost
  folder.
- **Edit remote files** — open a remote file in `$VISUAL`, `$EDITOR` or the
  editor set in `config.toml`, and upload it again when you save. A file that
  changed on the server in the meantime is never overwritten silently. The
  question offers "Show differences", which lists what the server's copy and
  yours differ by (files up to `[edit] compare_limit_mib`, 1 MiB by default).
- **Preview** — see the start of a file without downloading it.
- **Properties** — Alt+Enter or the context menu. It measures the size of the chosen files and folders (with a
  progress count you can cancel) and calculates a file's SHA-256 checksum, which
  you can compare with a digest you paste.
- **Permissions** — `P` on SFTP, SCP, FTP and FTPS (when the server accepts
  `SITE CHMOD`) and the local panel. The dialog has read, write and execute
  boxes, boxes for set user ID, set group ID and sticky, and an "Apply to
  everything inside folders" box. Links are not followed. WebDAV and S3 have no modes.
- **Compare folders** — `=` (or "Compare folders" in the palette) marks, in both
  panels, what differs between the two folders shown: only on this side, newer,
  older, a different size, or a file against a folder. It compares names, then
  modification time (2 seconds apart is equal), then size, and does not look
  inside subfolders. Press `=` again to turn it off.
- **Sorting** — by name, size, modification time or type (the file extension),
  ascending or descending. `Ctrl+S` cycles through them, and the column headers
  are clickable.
- **Search** — recursive filename search on either side, and a live filter
  (`/`) for the folder you are in. With `[search] preview` turned on (a
  checkbox in Settings), a pane below the results shows the
  start of the file under the cursor. A search reads up to `[search] max_depth`
  folder levels and keeps `[search] max_results` matches, then says the list
  was cut short. When it could not read some folders it says how many, because
  the results may be missing files. Search shows in the main window: the arrows step through the results and `Enter` shows the one you
  chose in the files. `Ctrl+F` from the same folder brings the list back;
  `Esc` or Close in Search discards it.
- **History** — a log of past transfers.
- **Bookmarks** — jump back to a local or remote folder on a given host.
- **Command palette** — `Ctrl+P` finds actions and hosts to connect or
  disconnect by name. Start the query with `>` to see only actions, `@` for
  only hosts, or `#` to search the files in the open folders.
- **Reopen last connections** — off by default. Turn it on with `[startup]
  reopen` in `config.toml` or in Settings. With
  `"ask"`, the empty remote panel and the command palette offer "Reopen last
  connections"; with `"auto"`, the connections open when the app starts, and
  the tab that was active comes back active. See
  [Configuration](configuration.md#reopening-connections).
- **One window** — a search bar on top opens the command palette. The main menu
  on the left has New, Servers, the tools (Files, Transfers, Terminals, Snippets) and
  Settings. Beside it, Servers shows a list of your connections and a column
  with the pages of the chosen one (Overview, Services, Ports, Containers,
  Logs, Resources, Security score, Kubernetes, Porthmos Node, Plans), plus
  Tunnels, SSH keys, Certificates and Hetzner Cloud for all servers. A narrow window hides the
  list first, then shrinks the menu to icons. The
  terminal opens in a bottom panel (`Ctrl+J`) and the agent in a panel on the
  right (`Ctrl+Shift+A`). Drag the edge of either to resize it; the sizes are
  remembered. The bottom panel and the agent can each be hidden. The window comes
  back at the size and position it had when you last quit, maximized if it was
  (on Wayland, only the size). A new connection makes its remote panel the
  active one. Settings also lets you rebind the shortcuts.
- **Settings** — pages for General (language, startup, updates, refresh, logs),
  Appearance, Files and editing, Terminal, Connections, Shortcuts and Agent. A
  change is saved as soon as you make it: a typed value when you press `Enter`,
  do something else in Settings or leave the page; `Esc` leaves without saving
  it. The address and context size of your own model server are saved with their
  Apply button. `Ctrl+P` can jump straight to a page.
- **Appearance** — a colour theme (system, dark, light or high contrast), an
  accent colour, the interface text size (any whole number from 9 to 32), the
  height of the rows in lists (compact, regular or roomy), how modified times
  are shown (ISO, local or relative), and the fonts of the terminal and of
  code. The folder the local panel starts in (the last one, your home folder or
  a folder you name) is set under General, Startup. Shortcuts that differ from
  their default are marked on the Shortcuts page.
- **Language** — every menu, dialog and message is available in English and
  Greek (Ελληνικά). The language comes from `[general] language` in
  `config.toml`, or from `PORTHMOS_LANG`, `LC_ALL` or `LANG` when that is
  `"auto"`, and anything unknown falls back to English. Settings also has a
  Language choice that applies at once. See
  [Configuration](configuration.md#language).

## Terminal

- **Terminals in the window** — `F4` opens a terminal in the bottom panel: your
  shell in the local folder, or an SSH session in the remote folder of an SFTP
  or SCP connection. Terminals have tabs, can be split right or down, and can be
  searched. `Ctrl+Shift+Space` moves the keyboard between the terminal and the
  rest of the window; see [Keybindings](keybindings.md#terminal).
- **An outside terminal** — "Open external terminal here" (or every `F4` with
  `[terminal] embedded = false`) uses your own terminal program, chosen with
  `[terminal] command`. A saved password is passed to `ssh` automatically when
  `ssh` is OpenSSH 8.4 or newer (or when `sshpass` is installed); otherwise
  `ssh` asks for it.
- **Safer pasting** — a paste with several lines is shown to you first when the
  shell would run it straight away.
- **Input methods** — the terminal accepts text from input methods (IME), used
  to type languages such as Chinese, Japanese or Korean, and accented letters.

## Telling servers apart

Give a connection an **environment** (Development, Staging or Production) and a
**colour** in its form, or as labels for a `~/.ssh/config` host. A terminal on
such a server carries the colour on its tab. It also shows a banner with the
server's name when the server is Production, or when one split holds terminals
of different servers. On a Production server, pasting several lines that can
remove files, damage a disk, turn the server off or lock you out asks first,
even in a shell that would not run them at once. This check covers pasting
only, not what you type.

## Working with servers

These work over SFTP and SCP connections, which can run commands. Monitoring
expects a Linux server. FreeBSD, macOS, OpenBSD, NetBSD and Windows servers are
not supported yet.

- **Overview** — a warning strip when a disk is 90% full or more or a service
  has failed, then cards for CPU, load, memory and network with a graph of the
  last 60 readings each. Below them are the disks, the network interfaces, an
  at-a-glance list that opens Services, Ports, Containers or Tunnels, and the
  process list. Empty mounts, idle interfaces and kernel threads are hidden
  until you ask for them. Select a process to terminate it, force kill it or
  change its priority; `Delete` terminates it. The Live control (Off, 2 s,
  10 s) refreshes the page by itself and is off until you choose it. Where a
  Porthmos Node answers and your role on it is operator or higher, the page
  shows what the Node last read, a few seconds old; changes to processes still
  go over SSH. The server is asked over SSH instead whenever the Node would show
  less, such as when it removed a secret from a command line. The page says
  which of the two it shows.
- **Services** — filter by All, Running, Stopped or Failed, with counts, in
  groups: failed, running, stopped but starting at boot, stopped and off at
  boot. Select a service to see its details, restart, reload, start or stop it,
  turn it on or off at boot, read its status, open its logs or ask the agent
  about it. `R` restarts and `L` opens the logs. Porthmos works with systemd,
  OpenRC, runit, SysV init and OpenWrt's procd. Without systemd there is no
  journal to follow, with OpenRC enable and disable apply to the `default`
  runlevel, and with runit a service's state can be unknown unless you are
  root. Porthmos uses `sudo` without a password when it is not root; `doas` is
  not supported. Where a Porthmos Node answers, the list is the one it last read,
  a few seconds old, while status and changes still go over SSH; otherwise
  the server is asked over SSH. The page says which of the two it shows.
- **Ports** — listening ports grouped as open to the network or this machine
  only, with the usual use of each port number, plus open connections and
  network interfaces. Select a port to check it, open a tunnel to it or copy its
  address. The Checks tab tests a port, pings a host or looks up a name from the
  server, not from your computer.
- **Containers** — Docker containers with live CPU and memory use. Start, stop,
  restart or remove them, read their output, open a shell inside, or browse and
  change their files in a normal file panel. Images, volumes, networks and
  Compose projects are listed under Containers in the server column: pull an image,
  remove unused images, volumes or networks, bring a project up (also from a
  Compose file on the server) or take it down.
- **Logs** — follow a file or the systemd journal, pause it, and filter by text
  or regular expression.
- **Tunnels** — local, remote and dynamic (SOCKS) port forwarding over a saved
  connection. A tunnel listens on the loopback address only, unless you opt in
  to other addresses. Each row says which connection carries it, and through
  which jump hosts.
- **Snippets** — save commands you run often, in folders and with tags. Write
  `{{name}}` for a value that is asked for each time. Run one on several
  connections at once (eight at a time, each given 60 seconds) and see every
  result, or send a one-line command to a terminal. "Compare output" groups the
  servers that returned the same thing and marks how the others differ from the
  largest group. Snippets can be imported and exported. They are stored as
  plain text, so do not put passwords in them.
- **SSH keys** — generate Ed25519 or RSA keys, import OpenSSH and PuTTY `.ppk`
  keys, install a public key on a server, choose the key a connection uses, and
  view or remove the keys a server accepts.
- **Resources** — the Resources page lists the Docker containers of a connected
  server and who owns each: installed by Porthmos (said by its `io.porthmos.*`
  labels), discovered, managed by someone else (Compose, Swarm, Kubernetes,
  Podman units) or unknown. Choose a checked-out manifest folder, an environment
  and the manifest's name for the server to see which apps are missing, stopped,
  on another image or no longer listed. It also lists the listening ports and
  the certificates the Security score looks at. Their owner is unknown, except a
  certificate in certbot's folder, which is managed by someone else. Ports and
  certificates are read on Linux only. On a systemd
  server it lists the services with their own unit file in `/etc/systemd/system`
  (owner unknown; services from distribution packages are not listed), and,
  where a Porthmos Node answers, the apps it deploys. The page
  only reads. Where a Node answers, it also lists the routes that Node holds and
  the deployments, plans and proxy changes it has announced since it started
  (kept in memory, so not a full record). With a manifest chosen, it also says
  which of the apps' host ports nothing listens on and which routes are missing,
  different or no longer listed. Certificates and blueprints are not compared,
  and workloads other than containers, systemd services and Node apps are not
  listed.
  Below the containers it lists the changes Porthmos made on that server, read from the audit log
  on this computer and matched by the connection's name. It does not list what you typed in a terminal,
  changes made inside a container's own tab, or anything done by hand or from another computer.
- **Security score** — the Security score page checks a connected Linux server
  and shows a score of 100, less points for each problem: risky services
  listening beyond loopback, weak `sshd -T` settings, expired or soon-expiring
  certificates (within 30 days) of nginx, Apache, Let's Encrypt and Caddy, and
  no scheduled backup. Each problem has a fix plan you follow yourself; the page
  only reads. Reading sshd's settings, every certificate and other users' jobs
  needs root or sudo without a password; what cannot be read is shown as unknown
  or read in part, never as fine, and takes no points off. A firewall is not
  read.
- **Backup check** — the score looks for restic and borg jobs (also borgmatic,
  resticprofile, autorestic and emborg) in cron and systemd timers, and in the
  scripts they run. Finding none, with everything read, takes 10 points. Finding
  one adds nothing: Porthmos does not check that it runs or can be restored.
  Other tools, jobs inside containers and backups made from outside, such as
  provider snapshots, are not seen.
- **Kubernetes** — the Kubernetes page looks at a cluster you already run:
  namespaces, workloads, events and a pod's last 500 log lines. It only reads.
  Give it the cluster's kubeconfig; `kubectl` (or `k3s kubectl`) on the chosen
  SSH server does the reading. The kubeconfig is kept encrypted on this computer
  (in memory only without a system keyring) and sent to that server's `kubectl`
  on standard input for each request, so the server's administrators can read
  it. One that runs programs or reads files there is not used until you allow
  it. The current context is used. It is kept under the connection's name, so
  after renaming the connection you add it again.
- **Hetzner Cloud** — the Hetzner Cloud page creates a server in your Hetzner
  project. Give it an API token with read and write access: it is kept encrypted
  on this computer (in memory only without a system keyring). Choose a name,
  location, server type, image and one of the public keys in `~/.ssh`, then
  review the current price of the server and its IPv4 address. Nothing is
  created until you confirm. The public key is added to the project if it is not
  there, the server is saved as a connection (`root`, over SFTP), and once you
  connect, the page offers the plan that installs the Porthmos Node. A create is
  never sent twice: when the reply is lost, the page looks for the server and,
  if it finds none, tells you to check the Hetzner Console. It remembers that
  create after a restart until you go back to the form. The audit log notes
  each create before it is sent and its result, never the token. The page also lists
  the project's servers with their type, location, IPv4 address and status (the
  first 500), and saves one that has no connection yet as an SFTP connection for
  the user `root`. A listed server can be deleted: the dialog reads what goes
  with it (disk and backups) and what stays and may keep costing money (Primary
  IPs without auto-delete, volumes, Floating IPs, snapshots), and asks for the
  server's name. A server with delete protection is refused, as is one that
  changed since the dialog was shown. The delete is sent once; when the reply is
  lost, the page looks the server up and reports it deleted only when Hetzner no
  longer has it and the token has not changed. The audit log notes the delete
  before it is sent and its result. Porthmos does not switch servers off.
- **Porthmos Node** — the Porthmos Node page asks the Node of a connected
  server what it can do, by running `porthmos-node bridge` over the SSH
  connection: no port is opened, and only silencing an alert changes anything. What the Node lacks is
  greyed, and where it can help a banner offers to install or update it through
  a plan you read and approve. Your account must be in the server's `porthmos` group. The page
  also says whether the server can run virtual machines (CPU support, KVM and
  libvirt) with the reason, and whether nested virtualization is on. Without a
  report it says that this is not known. It does not create or manage virtual
  machines.
- **Node history** — the History tab of the Porthmos Node page charts what the
  Node recorded over 1 hour, 24 hours, 7 days or 1 year: the server's CPU,
  memory and network, and the same three for one container at a time. It needs
  a Node that offers metrics. An older Node does not record the network traffic
  of containers, and a container that shares the server's or another container's
  network has none of its own; the tab says so where there are no figures. The
  server's figure leaves out Docker's own interfaces. The tab says when
  something was left out.
- **Alerts across servers** — the Alerts tab of the Porthmos Node page asks
  every connected server's Node how its checks stand, log checks included.
  Failing checks with the same group name are one alert, which lists the servers
  and checks behind it and any silence set on the server. A server that could
  not be read is named, so an empty list is not taken for all clear. It is read
  when you open the tab or press Refresh. An alert can be silenced for 1 hour,
  24 hours or 7 days, which sets the silence of each failing check on each
  server and nothing else of it; this needs the owner role there and a Node
  that offers it. The result is shown per server, and only a Node's
  confirmation counts as silenced. A longer silence is left as it is, and a
  silence cannot be lifted from the app.
- **Plans** — the Plans page changes a connected Debian or Ubuntu server from a
  blueprint: one of the built-in ones (Docker host, Caddy, k3s server, k3s agent,
  Argo CD, Porthmos Node, Remove Porthmos Node), or a TOML file of your own. Every
  command is shown before anything runs. You first allow the checks, then
  approve the changes. Output appears as it arrives, each step is verified, and
  a failure says what was changed and what was not. Steps that can be undone
  are rolled back only after you approve the commands. Steps that need root
  need root or sudo without a password. The page's Activity list shows past
  plans with who approved them and how they ended, and opens the audit log
  entries of each. It is read from the audit log, so it goes back as far as
  that log does.
- **Installing and updating the Node** — the Porthmos Node blueprint is for
  Debian 13 or Ubuntu 26.04 on x86_64 or arm64 with Linux 6.12 or newer. It
  installs the latest signed release, verified on the server, and never an older
  one. If an update leaves a part of the Node not running, it puts back the
  version that was running and its database; changes made on the Node during
  the update are lost. A failure that shows only after the update's check is not
  caught. If going back fails too, the output says where the database copy is.
- **Search across servers** — at the top of the Resources page, or with "Search
  containers, ports and services on all servers", find Docker containers by name
  or image, listening ports by port number (exact) or program name, and systemd
  services by name, on every server connected now, or only on those of one group
  or tag. Only services with their own unit file in `/etc/systemd/system` are
  read. Servers are read four at a time and the text is matched on your computer.
  What cannot be read says why, and each server shows at most 20 containers, 20
  ports and 20 services. A program is found only when your account may see its
  name.
- **Staged rollout** — after choosing a blueprint, tick other connected servers,
  one by one or all those of a group or tag, and set how many make a wave (10 to begin with). The checks run on all of them
  first; if one server is not connected or cannot be checked, nothing is planned.
  The commands are shown once, with the steps each server will run. After you
  approve, the servers of a wave run side by side; if any of them fails, or you
  stop, no later wave starts. After each wave, the last one too, its servers
  run the verify commands again and are checked for systemd units that have
  failed since the rollout began on them; a server that does not answer or does
  not pass stops the rollout, and the audit log records a failed health check for
  it. Nothing is undone by itself. Tick "Wait for me
  after each wave" to also approve every next wave. A retry runs the waves again
  and changes only what is missing. Rolling back goes one server at a time and stops at the first
  failure; the servers it did not reach can still be rolled back. Each server has
  its own entry in the Activity list and the audit log.
- **k3s cluster** — on the Plans page, tick the connected servers that join the
  chosen one and give the address they reach it at. One plan then installs the
  k3s server, writes each agent's `/etc/rancher/k3s/config.yaml` and starts it,
  and lists the nodes. The join token is read from the server only when it is
  written to an agent, and is sent on the command's input: it is not shown,
  stored or logged. Each machine needs its own host name. Where ufw is active,
  write `/etc/porthmos/k3s-nodes` on every machine first. A cluster has one k3s
  server; managing an existing cluster is not covered.
- **Manifest** — the Plans page also opens a local manifest repository (it needs
  `git` and no server). It shows the plan of the last commit, and adds or removes
  a route, adds or removes an app, or changes an app's image, each as a commit of
  its own, so a clone of that commit shows the same plan. A new app is its image,
  servers and ports (from 1024, not 2019); environment values and secret files
  are written by hand. An app with routes is not removed until they are. The diff is shown before anything is committed. Removing an entry leaves
  comment lines in place. It refuses to commit over uncommitted manifest changes
  and never pushes or runs git hooks. Nothing on a server changes until the
  commit is pushed and the plan approved there.
- **SSH certificates** — the Certificates page makes your own certificate
  authority, kept encrypted on this computer, and issues certificates that
  expire after 8 hours (24 at most). "Trust on a server" sets up a Debian 13 or
  Ubuntu 26.04 server to accept them next to ordinary keys, tests a login and
  undoes the change if it fails. If the connection or the app is lost first,
  the server undoes it by itself after 5 minutes (after a reboot in between,
  at the next attempt to trust it). It needs root or sudo without a password, and
  an offline recovery key already in root's `authorized_keys`. To log in,
  "Use for connection…" on that page sets the "Identity file" and "Certificate
  file" of a saved SFTP or SCP connection.
- **A certificate per person** — a certificate names its user and device, and
  each server account lists the users who may log in to it. The list you give
  in "Trust on a server" replaces the account's previous one, so enter everyone.
  Your own user name is this computer's login name. For someone else, issue a
  certificate with their user name, device and Ed25519 public key; send them the
  certificate shown, which they save next to their private key as
  `<key>-cert.pub`. Their private key never leaves their computer. Roles are
  still required but no longer open any account.
- **If you trusted a server with an earlier version** — certificates used to be
  accepted by role. Choose "Trust on a server" again for each server. Once you
  do, certificates issued before stop working there. This computer's certificate
  is renewed if it names no user and has not expired; issue new ones for anyone
  else. Other accounts on that server that listed roles now list only you, and
  the app names them: trust each again to set who may use it. Until you trust a
  server again, it keeps the old rules and refuses no revoked certificate.
- **Revoking** — "Revoke…" stops issuing to a user, or to one of their devices,
  and adds their serials (listed with the user and device in `ca/issued.log`
  next to the settings) to the list of every trusted server that has an open
  connection, under the same undo and test login as trusting it. The page says
  which servers were reached; one that was not refuses when the certificate
  expires, at most 24 hours later. Revoke the same name again to retry. There is
  no way back: use a new name. Your own user on this computer cannot be revoked
  from it. On each server reached, an SSH connection that the server's journal
  shows was opened with a revoked certificate is then closed; other logins by
  the same person, and programs they left running, are not. Revoking a whole
  user also removes their name from every account's list there. An account
  that listed nobody else leaves the `porthmos`, `porthmos-operator` and
  `porthmos-owner` groups, unless it is root, the account you are connected
  with or, for `porthmos-owner`, its only member. No account, file or
  `authorized_keys` line is removed. Revoking goes by name, so a revoked
  person's key can be certified again under another one. Only servers trusted from this version on
  are listed; trust the older ones again.

## Agent

The agent panel (`Ctrl+Shift+A`) lets an AI model look into the server you are
connected to. You choose the model service and bring your own key or account:
Claude, OpenAI, a ChatGPT account, GitHub Copilot, or a server of your own (Ollama, LM Studio,
llama.cpp or any OpenAI-compatible address). Your messages and the results of
its tools are redacted, then sent to that service. Redaction is pattern based,
so it can miss a secret.

### GitHub Copilot

In Settings, under Agent, choose GitHub Copilot and **Sign in with GitHub**. The
first time, Porthmos asks before it downloads GitHub's Copilot program (about
140 MB, under [GitHub's license](https://github.com/github/copilot-cli/blob/main/LICENSE.md)),
checks it against a checksum built into Porthmos, then shows a code to enter on
GitHub. The sign-in is kept in the system keyring.

Your redacted messages and tool results go to GitHub, which passes them to the
model it picks (`auto`) or the one you choose; the panel names the model that
answered. The program can use only Porthmos's tools, under the same approval
rules as every other service. What the program itself reports to GitHub is
covered by GitHub's terms, not by Porthmos.

Each request counts against your Copilot plan. The Free plan has a small monthly
allowance; **Manage usage** shows what is left.

**Sign out** forgets the sign-in, and can also remove the downloaded program. To
withdraw access on GitHub's side, use **Authorized apps**. Uninstalling Porthmos
removes the program.

Its tools are of three kinds:

- **Reading** — server details, metrics, processes, services, ports, network
  interfaces and connections, logs (also following one for up to 15 seconds),
  folders, files (also comparing two), containers and the tunnel list.
- **Commands** — running a shell command; starting, stopping and restarting a
  service; restarting a container or running a command inside it; writing a
  file; and testing a port, pinging a host or looking up a name from the server.
- **Through Porthmos** — copying a file between this computer and the server,
  and creating a tunnel.

Which of these ask you first depends on the mode, which you choose beside the
message box (hover a mode to read what it does):

| Mode | Reading tools | Commands |
| --- | --- | --- |
| Read-only | run | refused |
| Always ask | ask | ask |
| Auto (the default) | run | ask, except read-only commands |
| Allow | run | run |

- **Read-only commands in Auto:** commands that only report the state of the
  machine (`ls`, `df`, `du`, `free`, `uptime`, `ps`, `ss`, `ip addr`,
  `systemctl status`, `docker ps` and the like, alone or piped into `head`,
  `tail`, `wc`, `sort`, `uniq` or `grep`) run without a card. A command that
  reads the contents of a file or a log, writes, uses variables or changes
  anything still asks.

- **Always asked, in every mode:** commands that can remove many files, destroy
  a disk, turn the server off, lock you out or change many things at once, and
  commands Porthmos cannot read in full.
- **Also always asked:** writing a file, copying a file and creating a tunnel.
  A copied file goes through your transfer queue and never replaces one that is
  there; downloads go to your Downloads folder. A file whose name suggests it
  holds secrets is not uploaded. A tunnel it creates is saved with your others,
  where you can stop or delete it, and listens on this computer only.
- **Production servers:** you approve every tool the agent uses, and also every
  result before it is sent to the model. A Production card has a coloured
  heading.
- **The approval card** shows the exact command that will run and whether it
  uses `sudo` or which user runs it. A long script the agent generated is
  described in words, and a file write shows a diff against the current file.
  When the agent says how it will check the result or undo it, that is shown
  too, as the agent's own claim. A card with no answer for 20 minutes is
  refused.
- **Declining** a command can come with a reason, which is sent to the model so
  it follows what you said instead of retrying. Without one the model is told
  to say what it would do instead.
- **Remembering:** on a card you can allow all reads for the rest of this chat,
  which is kept with the chat. For a command, the button is "Always allow this
  command": it adds the command to the list of commands that run without asking
  in Auto mode (Settings, Agent, Rules), where you can remove it again. A command
  with `*` in it can only be allowed for the chat. A command that must always
  ask, and anything on a Production server, ignores it.
- **`sudo` always asks.** On a card for a command that uses `sudo` you
  can type the `sudo` password for that one command. It goes only to Porthmos
  and the server, is never shown to the model, is removed from the output and
  is not stored.
- **Your command lists** — in Settings, list commands that are always refused,
  and commands that run without asking in Auto mode. `*` matches any text. The
  second list never applies to a Production server or to a command from the
  "always asked" group.
- **Policies** — in Settings under Agent, give a policy a name, the highest mode
  it allows and its own two command lists, then choose it for a connection. Your
  general lists still apply. A connection whose policy was removed or cannot be
  read is held to Always ask. Removing a policy asks first.
- **Cloud or local** — mark a connection "Never send to a cloud model" to limit
  it to a model on your own computer.
- **Model per chat** — the model picker beside the message box applies to that
  chat only. The model chosen in Settings is the default for new chats. Models
  that cannot use tools are not offered.
- **The panel** names the server the chat is about, and the model is told which
  server and what day it is. Answers are shown with headings, lists, code and
  bold. A meter shows how much of the model's context the chat has used; when a
  chat outgrows it, the oldest tool results are shortened to make room. A run
  that was cut off has a Continue button, and `Esc` stops a run. A message typed
  while the agent works is queued and sent when it finishes.
- **Ask the agent** — in the command palette: ask about the selection in the
  terminal, about a log, a service, a process, or the file or folder under the
  cursor. The question is put in the message box for you to read and send.
  "Copy the agent conversation" copies the whole chat as text.
- **Conversations** are saved on your computer, 50 per connection. The list can
  be searched by title, and a chat can be renamed, continued or deleted.
  Continuing one sends it to the model again.

The agent's file tools refuse files that commonly hold secrets (`.env`, private
keys, credential files and most of `~/.ssh`). A shell command is not limited by
this, so read a command before you approve it. Add your own patterns in
Settings under Agent > Privacy, for all connections or for one; see
[Configuration](configuration.md#files-the-agent-never-sends).

## Audit log

The Audit view lists, in columns, what the agent did and what you changed on
servers, with actions named in words (in a narrow window each entry's parts
stand under each other). It can be filtered by connection, by who did it and by result, copied
as text, and by default shows each call once, on the row that says how it
ended; "Show every step" lists the asked and approved rows too. It records
snippet runs, process, service, container and Docker actions, SSH key changes,
and files you upload, edit, rename, delete or change permissions on. What you
type in a terminal is not recorded. Each record is chained to the one before it,
so a change to the log is noticed. The log starts a new file at 10 MB and keeps
the five before it. It stays on your computer.
