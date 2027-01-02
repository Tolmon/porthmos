#!/usr/bin/env python3
"""Layer check: fails when a workspace crate takes a dependency that is not listed here.

Crates are listed by name, so a renamed or new crate fails until this file says where it belongs.
"""
import json
import subprocess
import sys

# Every workspace crate, and the Porthmos crates it may depend on directly.
ALLOWED = {
    "porthmos-agent": ["porthmos-error", "porthmos-provider"],
    "porthmos-broker": ["porthmos-audit", "porthmos-error", "porthmos-exec", "porthmos-monitor", "porthmos-ops", "porthmos-redact", "porthmos-vfs"],
    "porthmos-connections": ["porthmos-error", "porthmos-i18n", "porthmos-kernel", "porthmos-monitor", "porthmos-protocol", "porthmos-storage", "porthmos-vfs"],
    "porthmos-copy": ["porthmos-i18n", "porthmos-vfs"],
    "porthmos-core": ["porthmos-agent", "porthmos-audit", "porthmos-broker", "porthmos-connections", "porthmos-copy", "porthmos-error", "porthmos-exec", "porthmos-files", "porthmos-ftp", "porthmos-highlight", "porthmos-i18n", "porthmos-kernel", "porthmos-keys", "porthmos-lfs", "porthmos-monitor", "porthmos-protocol", "porthmos-provider", "porthmos-redact", "porthmos-s3", "porthmos-scp", "porthmos-server-tools", "porthmos-sftp", "porthmos-storage", "porthmos-transfers", "porthmos-update", "porthmos-vfs", "porthmos-webdav"],
    "porthmos-feature-ca": ["porthmos-blueprint", "porthmos-ca", "porthmos-core", "porthmos-exec", "porthmos-kernel", "porthmos-protocol", "porthmos-ssh", "porthmos-storage", "porthmos-vfs"],
    "porthmos-feature-kubernetes": ["porthmos-connections", "porthmos-exec", "porthmos-kernel", "porthmos-storage"],
    "porthmos-feature-hetzner": ["porthmos-connections", "porthmos-kernel", "porthmos-storage"],
    "porthmos-feature-node": ["porthmos-api", "porthmos-client", "porthmos-exec", "porthmos-kernel", "porthmos-monitor", "porthmos-ops"],
    "porthmos-feature-plans": ["porthmos-blueprint", "porthmos-core", "porthmos-error", "porthmos-exec", "porthmos-kernel", "porthmos-manifest", "porthmos-redact", "porthmos-ssh", "porthmos-vfs"],
    "porthmos-feature-score": ["porthmos-exec", "porthmos-kernel", "porthmos-monitor"],
    "porthmos-feature-resources": ["porthmos-exec", "porthmos-feature-node", "porthmos-feature-score", "porthmos-kernel", "porthmos-manifest"],
    "porthmos-feature-settings": ["porthmos-broker", "porthmos-core", "porthmos-i18n", "porthmos-provider", "porthmos-update"],
    "porthmos-feature-terminal": ["porthmos-core", "porthmos-error", "porthmos-i18n", "porthmos-kernel", "porthmos-monitor", "porthmos-ssh", "porthmos-term", "porthmos-vfs"],
    "porthmos-feature-tunnels": ["porthmos-broker", "porthmos-core", "porthmos-error", "porthmos-i18n", "porthmos-kernel", "porthmos-tunnel", "porthmos-vfs"],
    "porthmos-files": ["porthmos-copy", "porthmos-highlight", "porthmos-i18n", "porthmos-kernel", "porthmos-lfs", "porthmos-monitor", "porthmos-storage", "porthmos-vfs"],
    "porthmos-gui": ["porthmos-core", "porthmos-feature-ca", "porthmos-feature-hetzner", "porthmos-feature-kubernetes", "porthmos-feature-node", "porthmos-feature-plans", "porthmos-feature-resources", "porthmos-feature-score", "porthmos-feature-settings", "porthmos-feature-terminal", "porthmos-feature-tunnels", "porthmos-ssh", "porthmos-term", "porthmos-ui"],
    "porthmos-highlight": [],
    "porthmos-i18n": [],
    "porthmos-kernel": [],
    "porthmos-provider": ["porthmos-error"],
    "porthmos-server-tools": ["porthmos-exec", "porthmos-i18n", "porthmos-kernel", "porthmos-monitor", "porthmos-protocol", "porthmos-vfs"],
    "porthmos-storage": ["porthmos-kernel", "porthmos-vfs"],
    "porthmos-transfers": ["porthmos-copy", "porthmos-i18n", "porthmos-kernel", "porthmos-lfs", "porthmos-vfs"],
    # crates/libs: MIT or Apache, so never a crate of the app
    "porthmos-ftp": ["porthmos-protocol", "porthmos-tls", "porthmos-vfs"],
    "porthmos-harness": ["porthmos-blueprint", "porthmos-exec", "porthmos-ssh"],
    "porthmos-keys": [],
    "porthmos-lfs": ["porthmos-vfs"],
    "porthmos-protocol": ["porthmos-error", "porthmos-exec", "porthmos-vfs"],
    "porthmos-s3": ["porthmos-protocol", "porthmos-tls", "porthmos-vfs"],
    "porthmos-scp": ["porthmos-exec", "porthmos-protocol", "porthmos-ssh", "porthmos-vfs"],
    "porthmos-sftp": ["porthmos-exec", "porthmos-protocol", "porthmos-ssh", "porthmos-vfs"],
    "porthmos-ssh": ["porthmos-error", "porthmos-exec", "porthmos-protocol", "porthmos-vfs"],
    "porthmos-term": [],
    "porthmos-tls": ["porthmos-protocol", "porthmos-vfs"],
    "porthmos-tunnel": ["porthmos-vfs"],
    "porthmos-ui": [],
    "porthmos-vfs": [],
    "porthmos-webdav": ["porthmos-protocol", "porthmos-tls", "porthmos-vfs"],
}
# A published library depending on a `publish = false` crate. Only what already existed; add no more.
EXCEPTIONS = set()
# Third-party crates no workspace crate may reach, directly or not (except those named).
BANNED = {"iced": ["porthmos-gui", "porthmos-ui"]}

meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--all-features"]))
packages = {p["id"]: p for p in meta["packages"]}
members = {packages[i]["name"]: packages[i] for i in meta["workspace_members"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}


def ours(package):
    # by where it comes from, never by what it is called
    source = package["source"]
    return source is None or "github.com/Tolmon/" in source + (package["repository"] or "")


def edges(package_id):
    for dep in nodes[package_id]["deps"]:
        if any(k["kind"] in (None, "build") for k in dep["dep_kinds"]):
            yield packages[dep["pkg"]]


errors = [f"{n}: workspace crate is not listed" for n in members.keys() - ALLOWED.keys()]
errors += [f"{n}: listed, but not a workspace crate" for n in ALLOWED.keys() - members.keys()]
for name, package in members.items():
    for dep in edges(package["id"]):
        if not ours(dep) or dep["name"] == name:
            continue
        if dep["name"] not in ALLOWED.get(name, []):
            errors.append(f"{name} must not depend on {dep['name']}")
        if package["publish"] != [] and dep["publish"] == [] and (name, dep["name"]) not in EXCEPTIONS:
            errors.append(f"{name} is published and must not depend on the internal crate {dep['name']}")
    seen, queue = set(), [package["id"]]
    while queue:
        for dep in edges(queue.pop()):
            if dep["id"] not in seen:
                seen.add(dep["id"])
                queue.append(dep["id"])
    for banned, exempt in BANNED.items():
        if name not in exempt and any(packages[i]["name"] == banned for i in seen):
            errors.append(f"{name} must not depend on {banned}")

if errors:
    sys.exit("\n".join(sorted(errors)))
