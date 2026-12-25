# Releasing

Only the repository owner releases. An upload to crates.io can't be undone: a version can be yanked, never replaced.

## What is released

The crates with `publish = true`, all at the workspace version. `scripts/release.py` reads the order from the manifests;
for 0.1.1 it is:

1. `sarathi-protocol`
2. `sarathi-log`, `sarathi-provider`, `sarathi-tools`
3. `sarathi-context`
4. `sarathi-core`
5. `sarathi`, `sarathi-eval`

The other workspace crates, such as `sarathi-mcp` and `sarathi-skills`, are not part of 0.1.1.

`sarathi-protocol` and `sarathi-provider` 0.1.0 were uploaded on 2026-12-25 from the commit tagged `v0.1.0`. A version
comes from one commit, so the first release of all eight crates is 0.1.1.

## Checklist

### 1. Before the day

- [ ] Every pull request meant for the release is merged, and CI is green on `main`.
- [ ] `CHANGELOG.md` covers them, and the version's heading has the release date: `## 0.1.1 (2026-12-28)`.
- [ ] The release diff has had its review.
- [ ] `python3 scripts/release.py 0.1.1` passes on `main`. It checks the metadata, the changelog and the licence copies,
      then builds every crate from its package. It uploads nothing.

### 2. Once per machine

- [ ] The crates.io account has a verified email address.
- [ ] `cargo login`, with a token that may publish new crates and new versions. Revoke the token after the release.

### 3. Upload

From a clean checkout of `main`:

```text
python3 scripts/release.py 0.1.1 --upload
```

It repeats the checks, stops if a crate name belongs to another project, asks you to type the version, and uploads the
crates in order.

0.1.1 takes ten minutes or more: crates.io takes five new crates at once and then one every ten minutes, and 0.1.1 has
six new ones. The script waits and goes on by itself. If it stops for another reason, fix the cause and run the same
command again from the same commit, even if `main` has moved on. It skips the crates that are already there, and stops
if one of them was made from another commit.

Later releases are meant to come from a GitHub Actions workflow with crates.io Trusted Publishing instead of a token.
Trusted Publishing can't create a crate, so the first upload of each new crate needs a token.

### 4. After

- [ ] Tag the released commit: `git tag -s v0.1.1 -m "Sarathi 0.1.1"`, then `git push origin v0.1.1`.
- [ ] `https://docs.rs/sarathi/0.1.1` and the other crates' pages are built.
- [ ] In a new project, `cargo add sarathi` and `cargo build` work.
- [ ] The root `README.md` and `docs/getting-started.md` say that the crates are on crates.io.
