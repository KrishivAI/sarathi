#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Check a release and, for the owner only, upload it to crates.io.

    python3 scripts/release.py                  # metadata and a packaged build, for any commit (CI runs this)
    python3 scripts/release.py 0.1.0            # every check and a packaged build; uploads nothing
    python3 scripts/release.py 0.1.0 --upload   # the same, then uploads after you type the version

The crates are those with `publish = true`; the order comes from their manifests, dependencies first. `--upload` can be
run again after a failure: crates already on crates.io at this version are skipped, if they were made from the same
commit. See RELEASING.md.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Every command names the registry, so that a default registry in the user's cargo configuration changes nothing.
REGISTRY = ("--registry", "crates-io")
# crates.io allows 5 new crates at once, then one every 10 minutes.
LIMIT_WAIT_S = 610
LIMIT_TRIES = 6
LIMIT_TEXT = ("too many new crates", "too many requests")
REQUIRED = ("description", "license", "repository", "readme", "keywords", "categories", "rust_version")
PACKAGE_FILES = ("LICENSE", "NOTICE", "README.md", "src/lib.rs")


def fail(message: str) -> None:
    sys.exit(f"release: {message}")


def output(*cmd: str) -> str:
    done = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        fail(f"{' '.join(cmd)} failed:\n{done.stderr.strip()}")
    return done.stdout


def release_set(metadata: dict) -> dict[str, dict]:
    """The workspace crates that may be published (`publish = false` is an empty registry list)."""
    return {p["name"]: p for p in metadata["packages"] if p["publish"] is None or p["publish"]}


def publish_order(crates: dict[str, dict], workspace: set[str]) -> list[str]:
    """Dependencies first, then by name. A dev-dependency with a version must be on crates.io too, so it counts."""
    needs: dict[str, set[str]] = {}
    for name, package in crates.items():
        needs[name] = {d["name"] for d in package["dependencies"] if d["name"] in workspace and d["req"] != "*"}
        missing = needs[name] - crates.keys()
        if missing:
            fail(f"{name} depends on {', '.join(sorted(missing))}, which is not in the release set")
    order: list[str] = []
    while len(order) < len(crates):
        ready = sorted(n for n in crates if n not in order and needs[n] <= set(order))
        if not ready:
            fail("the release set has a dependency cycle")
        order += ready
    return order


def check_metadata(crates: dict[str, dict], version: str | None) -> None:
    for name, package in crates.items():
        if version and package["version"] != version:
            fail(f"{name} is version {package['version']}, not {version}")
        missing = [f for f in REQUIRED if not package.get(f)]
        if missing:
            fail(f"{name} has no {', '.join(missing)} in Cargo.toml")
        if len(package["keywords"]) > 5 or any(len(k) > 20 for k in package["keywords"]):
            fail(f"{name}: crates.io takes at most 5 keywords of at most 20 characters")
        for dep in package["dependencies"]:
            if (dep["source"] or "").startswith("git+"):
                fail(f"{name} depends on {dep['name']} from git")


def check_changelog(version: str) -> None:
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    if not re.search(rf"^## {re.escape(version)} \(\d{{4}}-\d{{2}}-\d{{2}}\)$", text, re.MULTILINE):
        fail(f"CHANGELOG.md has no '## {version} (YYYY-MM-DD)' heading")


def check_checkout() -> str:
    """An upload comes from a clean checkout of a commit on main. Returns that commit."""
    if output("git", "status", "--porcelain"):
        fail("the checkout has changes; release from a clean one")
    output("git", "fetch", "--quiet", "origin", "main")
    # An ancestor will do: a second run finishes the release from the same commit, even if main has moved.
    behind = int(output("git", "rev-list", "--count", "HEAD..origin/main"))
    if int(output("git", "rev-list", "--count", "origin/main..HEAD")):
        fail("HEAD has commits that are not on origin/main")
    commit = output("git", "rev-parse", "HEAD").strip()
    origin = output("git", "remote", "get-url", "origin").strip()
    print(f"release: from commit {commit} of {origin}, {behind} commits behind its main", flush=True)
    return commit


def check_commit(commit: str) -> None:
    """A first release waits between uploads; the checkout must not move meanwhile."""
    if output("git", "rev-parse", "HEAD").strip() != commit:
        fail(f"the checkout is no longer at {commit}. Go back to it and run the same command again.")


def on_crates_io(name: str, version: str | None = None) -> str | None:
    """What cargo tells about this version of the crate, or without a version, the newest. None if there is none."""
    # Outside the workspace: inside it, cargo would describe the local crate.
    with tempfile.TemporaryDirectory() as empty:
        cmd = ("cargo", "info", *REGISTRY, f"{name}@{version}" if version else name)
        done = subprocess.run(cmd, cwd=empty, capture_output=True, text=True, check=False)
    if done.returncode == 0:
        return done.stdout
    if "could not find" not in done.stderr:
        fail(f"could not ask crates.io about {name}:\n{done.stderr.strip()}")
    return None


def check_name(name: str, repository: str) -> None:
    """Stop before the first upload if a name is somebody else's: the release would end halfway, for good."""
    about = on_crates_io(name)
    if about is not None and f"repository: {repository}" not in about.splitlines():
        fail(f"crates.io has a crate named {name} that is not from {repository}; nothing was uploaded in this run")


def uploaded_commit(name: str, version: str) -> str | None:
    """The commit that cargo recorded in a crate on crates.io. `on_crates_io` has just downloaded that crate."""
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    for info in home.glob(f"registry/src/index.crates.io-*/{name}-{version}/.cargo_vcs_info.json"):
        return json.loads(info.read_text(encoding="utf-8")).get("git", {}).get("sha1")
    return None


def not_uploaded(order: list[str], version: str, commit: str) -> list[str]:
    """The crates still to upload. One that is there already must come from this commit: all of a version share one."""
    left = []
    for name in order:
        if on_crates_io(name, version) is None:
            left.append(name)
            continue
        found = uploaded_commit(name, version)
        if found != commit:
            fail(
                f"crates.io has {name} {version} from commit {found or 'unknown'}, not {commit}. If the crate is yours, "
                "check out that commit and run the same command again. If it is somebody else's, stop."
            )
    return left


def package(order: list[str], allow_dirty: bool) -> None:
    """Package every crate and build each from its package, the others taken from their packages too."""
    selected = [arg for name in order for arg in ("-p", name)]
    extra = ["--allow-dirty"] if allow_dirty else []
    for name in order:
        files = set(output("cargo", "package", "--list", "--locked", "-p", name, *extra).splitlines())
        missing = [f for f in PACKAGE_FILES if f not in files]
        if missing:
            fail(f"the package of {name} lacks {', '.join(missing)}")
    build = ["cargo", "package", "--locked", *REGISTRY, *extra, *selected]
    if subprocess.run(build, cwd=ROOT, check=False).returncode != 0:
        fail("a package does not build")


def upload(name: str, version: str, commit: str) -> None:
    for attempt in range(1, LIMIT_TRIES + 1):
        check_commit(commit)
        cmd = ["cargo", "publish", "--locked", *REGISTRY, "-p", name]
        messages = ""
        with subprocess.Popen(cmd, cwd=ROOT, stderr=subprocess.PIPE, text=True) as run:
            for line in run.stderr or ():
                sys.stderr.write(line)
                messages += line.lower()
        if run.returncode == 0:
            return
        limited = any(text in messages for text in LIMIT_TEXT)
        if not limited or attempt == LIMIT_TRIES:
            break
        print(f"release: crates.io limits new crates; trying {name} again in {LIMIT_WAIT_S // 60} minutes", flush=True)
        time.sleep(LIMIT_WAIT_S)
    fail(f"{name} {version} was not uploaded. Fix the cause and run the same command again.")


def main() -> None:
    parser = argparse.ArgumentParser(description="Check a release; with --upload, publish it to crates.io.")
    parser.add_argument("version", nargs="?", help="the version to release; without it, only the packages are checked")
    parser.add_argument("--upload", action="store_true", help="owner only: upload to crates.io, which can't be undone")
    args = parser.parse_args()
    if args.upload and not args.version:
        parser.error("--upload needs the version")

    metadata = json.loads(output("cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"))
    crates = release_set(metadata)
    order = publish_order(crates, {p["name"] for p in metadata["packages"]})
    print("release: order:", " -> ".join(order), flush=True)
    check_metadata(crates, args.version)
    if args.version:
        check_changelog(args.version)
    output("bash", "scripts/license-copies.sh")
    commit = check_checkout() if args.upload else ""
    package(order, allow_dirty=not args.upload)
    if not args.upload:
        print("release: every check passed; nothing was uploaded")
        return

    left = not_uploaded(order, args.version, commit)
    if left:
        for name in left:
            check_name(name, crates[name]["repository"])
        print(f"release: this uploads {len(left)} crates at {args.version}, for good: {', '.join(left)}")
        if input(f"Type {args.version} to go on: ").strip() != args.version:
            fail("stopped; nothing was uploaded")
    for name in left:
        upload(name, args.version, commit)
    print(f"release: {args.version} is on crates.io. Next: the tag (RELEASING.md, step 4).")


if __name__ == "__main__":
    main()
