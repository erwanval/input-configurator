# ADR 0020: T9 — CI checks on GitHub Actions; releases built and signed on the author's machine

- **Status:** Accepted (2026-11-28). Partly superseded by ADR 0023 (2026-12-10): where releases are published (the source repository, made public).
- **Related:** `SPEC.md` §2, §6.3 (Installation, Updates); `ROADMAP.md` T9, M0, M5; ADRs 0002, 0010, 0011, 0012, 0013 (T2), 0019 (T8); spike T0 (`spikes/t0/build/`, `spikes/t0/release/`).

## Context

- A release is one `.tar.gz` holding the GUI, the service and the static helper, with the udev rule, the icon, and the helper's and the rule's own signatures; the archive is signed as a whole with minisign, and the `.minisig` trusted comment carries the version. The signed release lists the helper's and the rule's checksums (`SPEC.md` §6.3).
- The service and the GUI are built on an old glibc baseline (ADR 0010; spike T0: AlmaLinux 8, glibc 2.28, in podman); the helper is static musl and its build was reproducible in the spike, so an unchanged helper never asks for root.
- **The minisign private key** is the update chain: losing it breaks updates, leaking it lets someone publish "updates" (ADR 0002). ROADMAP T9: keep it off CI if practical.
- No test feature (`simulated-devices`, `slint/mcp`, and `trace-input` from ADR 0019) may ship (ADR 0012).
- The in-app updater reads GitHub Releases (`SPEC.md` §6.3). **The source repository is private.** GitHub's releases API and release downloads of a private repository need authentication, so a friend's copy of the app couldn't check for or download updates from it.
- Layers 1 and 3 of the test harness (engine tests, headless GUI) run in CI; device and system tests run locally (ADR 0012). A private repository on GitHub's free plan has a monthly budget of Actions minutes.

## Decision

### CI (GitHub Actions, on every push and pull request)
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo xtask test 1` (engine and pure crates) and `cargo xtask test 3` (headless GUI, Slint's testing backend).
- **Dependency checks** (ADR 0013): the service's `cargo tree` contains no GUI crate; the helper's contains only `helper-proto`, `rustix` and their dependencies; `cargo deny` for licences (MIT-compatible, with the Slint royalty-free licence allowed for Slint's crates only) and advisories.
- Rust cache between runs (`Swatinem/rust-cache`), one Linux job, so a run stays within a few minutes.

### Releases (`cargo xtask release <version>`, on the author's machine)
1. Refuses to run on a dirty tree or without a `v<version>` tag on `HEAD`.
2. Builds the service and the GUI in the AlmaLinux 8 container (ADR 0010) and the helper for `x86_64-unknown-linux-musl`, each in its own Cargo command (ADR 0013), from a clean target folder.
3. **Checks the binaries before signing:**
   - no test feature: the service's `--version` lists no build feature, and `cargo tree -e features` for each binary shows none of `simulated-devices`, `slint/mcp`, `trace-input`;
   - the service's and the GUI's `NEEDED` libraries are only glibc's, `libgcc_s.so.1` and (service) `libudev.so.1`, with no symbol newer than `GLIBC_2.28`;
   - the helper has no interpreter and no `NEEDED` entry (static), and building it twice gives the same checksum.
4. Writes `manifest.toml` (version, helper protocol version, SHA-256 of each file) into `input-configurator-<version>/`, signs the helper and the udev rule (their own `.minisig`, for the helper's install mode), packs the `.tar.gz`, and signs it with the version in the trusted comment.
5. Prompts for the key's passphrase (minisign's own prompt). The key never leaves the author's machine.
6. Publishes with `gh release create --repo <releases repository>` (below), using the release notes from `CHANGELOG.md`'s section for that version (the GUI shows them, `SPEC.md` §6.3).
- Before publishing, the release is tested in the test VMs with the release mock (ADR 0012, layer 5): first run and an update from the previous release.

### Versions
- `MAJOR.MINOR.PATCH`, `0.x` until v1; tags `v<version>`. The IPC version (ADR 0014), the format version (ADR 0015) and the helper protocol version are separate integers, bumped only when they change.

### The signing key
- A minisign key pair with a passphrase. The secret key lives on the author's machine (outside the repository) with an offline backup; the public key is built into the app.
- **Rotation**, if ever needed: a release signed with the old key ships the new public key; later releases use the new key. A leaked key means telling the friends directly and shipping that rotation release.

### Where releases are published
- **A public repository that holds only releases** (no source), e.g. `input-configurator-releases`. The source repository stays private. The updater's release URL points at the public one, and the release command publishes there.
- The public repository's README says what the app is and links nothing private. Release notes and assets are its only content.

## Rejected options

| Option | Why not |
|---|---|
| **Releases built and signed in CI** | The signing key would be a CI secret, usable by anything that runs in the workflow; ROADMAP T9 and ADR 0002 ask to keep it off CI. |
| **Releases built in CI and signed locally** | Adds a download-verify-sign round trip for a personal project. The local build in the same container, from a tagged clean tree, gives the same baseline. Can be revisited if friends start contributing. |
| **No CI at all** (local checks only) | The pure tests and lints are cheap to run on every push, and catch a forgotten `clippy` or a GUI dependency in the service. |
| **Device and system tests on GitHub Actions** | No uhid or root on hosted runners, and the private repository's minutes (ADR 0012). |
| **A token in the app** to read a private repository | Anyone with the app could read the token, and it grants access to the source. |
| **Making the source repository public** | A bigger step than the updater needs; it stays possible later (the licence is MIT and tracked files follow `AGENTS.md`'s privacy rules). |

## Consequences

- Every release goes through one command whose checks block a release with a test feature, a newer glibc symbol or a changed helper build.
- The author's machine is the only place a release can be signed; the key's backup is the author's responsibility.
- The updater's release URL is a build-time setting (as in spike T0's `T0_API`), so tests use the release mock and releases use the public repository.
- The author creates the public releases repository before the first release (M5).
- M0 sets up CI and `xtask`; M5 the first real release and update.

## Amendments

### 2026-12-10
- **The public key** built into the GUI and the helper is read from the tracked file `data/release/minisign.pub` (a public key, safe to share). The author generates the key pair once on their machine (ROADMAP M5).
- **Test key:** routine test builds (the test VMs, layer 5) set `IC_TEST_PUBLIC_KEY` at build time to a test key's public half, which replaces the tracked key. `cargo xtask release` refuses to run while it is set. The test before publishing still uses the real key, with the release mock serving the signed release (ADR 0012, layer 5).
- **Trusted comments** name the release and the file: `version=<version> file=<name>`, for the archive and for the helper's and the rule's own signatures, so a signature can't be moved to another file or release. The keys are Ed25519 (minisign 0.10 now defaults to a post-quantum algorithm that `minisign-verify` doesn't read).
- **The manifest** also holds the configuration format version (ADR 0015): a rollback restores the before-update backup only when it differs (`SPEC.md` §6.3).
- **Commands:** `cargo xtask release-key` (once), `cargo xtask release <version>` (build, check, sign; the result also goes to the release mock), `cargo xtask publish <version>` (after the VM test, with a typed confirmation), `cargo xtask release-test <version> [--broken]` (test key, `IC_TEST_VERSION`, mock only). Signing runs in `ic-release`, a tool crate that is never shipped (ADR 0013 amendment of 2026-12-10). The build container is `tools/release/Containerfile`, built with the pinned toolchain.
- **`IC_RELEASES_URL` at run time** overrides the build-time URL, so a real release can be tested against the mock before it's published; signatures are checked the same way.
