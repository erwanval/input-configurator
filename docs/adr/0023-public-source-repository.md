# ADR 0023: The source repository is public and holds the releases

- **Status:** Accepted (2026-12-10). Partly supersedes ADR 0020: its "Where releases are published" point.
- **Related:** `SPEC.md` §2, §6.3 (Updates); `ROADMAP.md` M5; ADRs 0002, 0011, 0012, 0020.

## Context

- ADR 0020 kept the source repository private and published releases in a second, public repository that holds only releases: GitHub serves a private repository's releases API and downloads only with credentials, and a friend's copy of the app has none.
- Since then, the tracked files were reviewed so that the source repository may become public (progress log of 2026-12-10): personal preferences moved to untracked configuration, and `AGENTS.md`'s Privacy rules keep personal paths, serial numbers and keystroke logs out of tracked files. No key, signature or log file was ever committed (checked with `git log --all` on 2026-12-10).
- The release signing key never reaches CI (ADR 0020), so CI holds no secret that a pull request could read.
- The updater's release URL is a build-time setting (`IC_RELEASES_URL`, ADR 0020), so where releases live changes one value and the release command's target, not the updater's code.
- Installed copies only ever poll the URL they were built with: moving releases later needs one bridging release published at the old place.

## Decision

- **The source repository becomes public**, and releases are published in it: `gh release create` on the source repository, from the `v<version>` tag that ADR 0020's release command already requires on `HEAD`.
- The updater's release URL is that repository's "latest release" API URL.
- Everything else in ADR 0020 stands: releases built, checked and signed on the author's machine, the key off CI, the same checks and manifest.
- The author makes the repository public before the first release (ROADMAP M5). Agents never change the repository's visibility.

## Rejected options

| Option | Why not |
|---|---|
| **A public releases-only repository** (ADR 0020) | Two repositories to keep in step (tags in one, releases in the other) for no gain once the source may be public. Friends couldn't read what the root helper does before they type their password. |
| **Releases outside GitHub** (own web server, object storage) | Infrastructure to run, which SPEC §2 rules out. |

## Consequences

- One repository: the tag, the release and its notes live together, and friends can read the helper's code (ADR 0001) and file issues where the code is.
- CI minutes stop being a limit (GitHub Actions is free for public repositories). Device and system tests still run locally: they need the libvirt test VMs (ADR 0012).
- The progress logs, ADRs and hardware notes become public. The Privacy rules in `AGENTS.md` (and the author's own pre-commit check) are what keep them shareable; a slip is public as soon as it is pushed.
- The Slint credit stays in the app (SPEC §6.4); a badge on the releases page would now be possible, but isn't needed.
- Renaming or moving the repository later breaks the update check of installed copies unless a bridging release is published first (GitHub's redirect for renamed repositories isn't relied on).
