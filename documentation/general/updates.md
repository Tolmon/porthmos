# Updates and release channels

## Updates

Porthmos looks for a newer version in the background and, by default, downloads
and verifies it while you work. It never replaces the running program. When an
update is ready, `↑ 2026.6.0 installs on quit` appears in the status bar, and
the new version is installed when you quit normally (closing the window or
`Cmd/Ctrl+Q`). Porthmos then prints
`Porthmos updated to 2026.6.0.` to the terminal it was started from, and the
next start is the new version. Closing the terminal window or killing the
process installs nothing; the update stays ready for the next normal quit.

Every download is checked against a signature made with a key built into the
program, so a compromised download host cannot push code. The only request made
is the one that asks for the latest version, and it carries just
`User-Agent: porthmos-gui/<version>`.
A copy owned by a package manager (a system package, Homebrew, `cargo install`)
is never replaced; the badge then reads `↑ 2026.6.0 available`.

The installers record how they installed Porthmos in a `porthmos-gui.origin`
file beside the program (`installer`), and Settings > Updates shows it. A package
ships that file with `package` in it, which makes Porthmos leave updating to the
package manager wherever the program is. A copy without the file is portable.

### Linux packages

The `.deb` and `.rpm` packages install the program in `/usr/lib/porthmos`, link it
from `/usr/bin` and add a menu entry. Each release page carries them, with a
signed `SHA256SUMS` file for
[verifying a download](#verifying-a-download). There is no package repository yet,
so a newer version is installed by hand with the same command:

```sh
sudo apt install ./porthmos-gui_<version>_amd64.deb   # Debian, Ubuntu
sudo dnf install ./porthmos-gui-<version>-1.x86_64.rpm   # Fedora
```

They need glibc 2.35 or newer (Debian 12, Ubuntu 22.04, current Fedora). A copy
that `install.sh` put in your home folder comes first on `PATH` and in the
applications menu; remove it with `uninstall.sh` when you switch to a package.

To build them from a release build, with `dpkg-deb` and `rpmbuild` installed:

```sh
scripts/release/linux-packages.sh target/release/porthmos-gui <version> x86_64 dist
```

Set `mode` in the `[update]` table of `config.toml`: `"auto"` (the default),
`"notify"` (show the badge, download and install nothing) or `"off"` (never
check). `interval_hours` sets how often it checks. "Check for updates" in the
command palette (`Ctrl+P`) checks right away and always says what it found.

From a script, `porthmos-gui update` checks, downloads
and installs the latest version without starting the interface, and
`porthmos-gui update --check` only reports whether a newer version exists. Both
ignore `mode`.

The program is not code-signed, so macOS Gatekeeper and Windows SmartScreen may
warn the first time you run a downloaded copy, and for the Windows installer.
The installer is only for the first install: updates download the program
archive, never the installer, and replace the installed program in place.

## Verifying a download

`install.sh` does this itself and installs nothing if the signature or the
checksum does not match. It needs OpenSSL 3 or newer (on macOS,
`brew install openssl@3`). The script itself is not signed.

Each release carries `SHA256SUMS` and its Ed25519 signature `SHA256SUMS.sig`.
The public key is [`scripts/release/checksums.pub`](../../scripts/release/checksums.pub)
in the repository; take it from there, not from the place you downloaded from.
It is not the key the app uses for updates. Releases published before the key
was added have no signature.

Download your file, `SHA256SUMS`, `SHA256SUMS.sig` and `checksums.pub` into one
folder, then run (needs OpenSSL 3; the `openssl` that comes with macOS is not
enough):

```sh
printf -- '-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEA%s\n-----END PUBLIC KEY-----\n' "$(cat checksums.pub)" > checksums.pem
base64 -d SHA256SUMS.sig > SHA256SUMS.sig.bin
openssl pkeyutl -verify -pubin -inkey checksums.pem -rawin -in SHA256SUMS -sigfile SHA256SUMS.sig.bin &&
  sha256sum -c --ignore-missing SHA256SUMS
```

It must print `Signature Verified Successfully` and then `OK` for your file. If
either is missing, do not install the file.

### Signing the checksums (maintainers)

The release job signs with two secrets of the repository's `release`
environment, and fails, publishing nothing, if one is missing or does not match
its public key:

| Secret | Signs | Repositories | Public key |
| --- | --- | --- | --- |
| `PORTHMOS_SIGNING_KEY` | the update manifest | porthmos, porthmos-node | `TRUSTED_PUBLIC_KEYS` in `porthmos-core` and `porthmos-release` |
| `PORTHMOS_CHECKSUMS_KEY` | `SHA256SUMS` | porthmos | `scripts/release/checksums.pub` |

To replace a key, run `scripts/release/porthmos-release.sh keygen` on a machine
you trust, keep an offline backup of the private key, then run
`gh secret set <name> --env release --repo Tolmon/<repository>` for each
repository in the table and commit the public key. The checksum key is also in
`scripts/install/install.sh`. Installed apps only update to releases signed with
a key they already trust.

## Release channels

Porthmos is released on two channels, each with its own tags, version and
update feed. Only the preview channel is published for now; there is no stable
release yet.

| Channel | Built from | Tag | Good for |
| --- | --- | --- | --- |
| Stable | `main` | `2026.5.0` | Everyday use (not published yet). |
| Preview | `development` | `2026.5.0-dev` or `2026.5.0-dev.1` | Trying new features early. May be less polished. |

A tag is the version itself, so the tag `2026.5.0-dev.1` is version
`2026.5.0-dev.1`. The first number is the year. A suffix other than `-dev` or
`-dev.N`, such as `2026.5.0-rc.1`, makes a candidate: it is published as a
pre-release but is not offered through any feed. To give a release notes,
create an annotated tag (`git tag -a 2026.5.0 -m "notes"`); the notes are the
tag message. Older tags with a letter after the year (`2026G.5.0.dev.5`, and
`2026T.…` for the terminal app, which is no longer released) belong to the old
format; they stay as history and new ones are refused.

All builds are made for Linux, macOS and Windows. A build only follows its own
channel: a stable build is never offered a preview build. A preview build keeps
following the preview feed until you leave the channel by running `install.sh`
without `--preview`.

The feeds are rolling releases on GitHub that always hold the newest build and
its signed `latest.json`: `gui-stable` and `gui-preview`. Preview downloads are signed with the same key as stable ones.
