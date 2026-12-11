# Making a release

Releases are built, checked and signed on the author's machine, then published to this repository's GitHub Releases. Why it works this way: ADR 0020 (the build, the checks, the signing key) and ADR 0023 (the public repository). What a release contains and how the app installs and updates it: `SPEC.md` §6.3. Building and testing in general: `docs/development.md`.

The signing key is what lets friends' copies of the app trust an update, including the root helper it may install. It never leaves the author's machine, and never goes into CI.

## Once

1. **Tools:** `podman` (the build container), `gh` logged in to GitHub (`gh auth login`), and the test VMs (`docs/development.md`).
2. **The key pair:** `cargo xtask release-key`. It asks for a passphrase, writes the secret key to `~/.minisign/input-configurator.key` (or `$IC_RELEASE_KEY`) and its public half to `data/release/minisign.pub`.
   - Commit `data/release/minisign.pub`: the app and the helper are built with it.
   - Keep an **offline backup** of the secret key and its passphrase. Without them no update can reach installed copies: everyone would have to reinstall by hand.
3. **The repository is public** before the first release, so installed copies can read its releases without credentials. The author changes this on GitHub (Settings → General → Danger Zone). Agents never do.

## Each release

### 1. Prepare it on a branch

- **The version:** `version` under `[workspace.package]` in `Cargo.toml` (`MAJOR.MINOR.PATCH`, `0.x` until v1), then `cargo check` to update `Cargo.lock`. Three other numbers change only when what they describe changes (ADR 0020): `IPC_VERSION` (`crates/ipc`), the configuration format `VERSION` (`crates/model`), and the helper's `PROTOCOL` (`crates/helper-proto`). The helper's own crate version stays `1.0.0`, so an unchanged helper builds byte for byte the same and an update doesn't ask for the password.
  - Two GUI screenshots show the version (`settings-about`, `settings-backups`): `IC_UPDATE_SNAPSHOTS=1 cargo xtask test 3`, then check that only the version changed in them.
- **The notes:** a `## <version>` section at the top of `CHANGELOG.md`. The app shows it before an update, and it becomes the GitHub release's text. Write it for the friends who use the app: what changed for them.
- **All the tests:**

  ```sh
  cargo xtask ci
  cargo xtask test 2
  cargo xtask release-test 0.1.0 && cargo xtask release-test 0.2.0 && cargo xtask release-test 0.3.0 --broken
  cargo xtask test 5
  cargo xtask test 5 --vm fedora-gnome --vm fedora-kde
  ```

  Fedora GNOME runs before every release, Fedora KDE at each milestone's end. The checks that need a person (real devices, games), listed in the roadmap item, are done too.
- Squash-merge into `main` and push.

### 2. Tag and build

```sh
git switch main && git pull
git tag v<version>
cargo xtask release <version>
```

`release` refuses to run on a dirty tree, without the `v<version>` tag on `HEAD`, with a version that differs from `Cargo.toml`, without a `CHANGELOG.md` section, or with a test setting (`IC_TEST_PUBLIC_KEY`, `IC_TEST_VERSION`) in the environment. Then it:

1. builds the service and the GUI in the AlmaLinux 8 container, and the static helper, with the update URL of this repository's releases;
2. checks the binaries: no test feature, only the allowed libraries, no glibc symbol newer than 2.28, a static helper, and the same helper again from a second build;
3. writes the manifest, signs the helper, the udev rule and the archive. **It asks for the key's passphrase once**;
4. puts the result in `target/release-build/real/out/<version>/` (`input-configurator-<version>.tar.gz`, its `.minisig` and `notes.md`), and into the release mock with the latest published release, for the next step.

If a check fails, nothing is signed. Fix the cause on a branch, merge, delete the local tag (`git tag -d v<version>`) and start this step again.

### 3. Test the signed release in the VMs

```sh
cargo xtask test 5 --only 00 --only 30
cargo xtask test 5 --vm fedora-gnome --only 00 --only 30
```

`30-release.sh` installs the latest published release with the quick install script (`install.sh`), then updates it to the new one through the in-app updater, exactly as an installed copy will, with the real signatures. For the first release there is nothing published yet: it installs the new one with the script. Then it uninstalls. Each VM's log is in `target/test-vm/<vm>/layer5/30-release.sh.log`.

If it fails, don't publish: delete the local tag and fix it as in step 2.

### 4. Publish

```sh
git push origin v<version>
cargo xtask publish <version>
```

`publish` shows what it's about to publish and waits for you to type `yes`. Then it creates the GitHub release `v<version>` with the archive, its signature and the notes. From that moment, installed copies offer the update, and the README's install command installs this version.

### 5. After publishing

- On your own installed copy: Settings → Updates → **Check now**, then **Update**.
- Once in a while, a first run by hand in a VM's `clean` snapshot, which has no test shortcuts: revert to it, open the VM's window (virt-manager), run the README's install command in Konsole and type the password in the real prompt.

## When something goes wrong

- **A bad release is out.** Publish a fixed one with a higher version as soon as you can: the app never goes back to an older version by itself. Until then, `gh release edit v<version> --draft` hides the bad one, so new installs and update checks get the previous release again. Copies that already updated stay on it until the fix. The README tells users how to go back to an older version by hand.
- **The update failed on a friend's computer.** The app rolls back by itself when the new service doesn't answer within 10 seconds, and restores the before-update backup when the configuration format changed. Ask for the output of *Show details*, or of `journalctl --user -u input-configurator`.
- **The key leaked.** Tell the friends directly. The way out (ADR 0020, "Rotation") is a release built with a new public key but signed with the **old** key, since installed copies and their helper check updates with the key they were built with; every later release is signed with the new key. **The tools don't do this yet:** `release` builds with the key in `data/release/minisign.pub` and checks its signatures against that same key. It's a short change, to plan with an agent before it's needed.
- **The key is lost.** Installed copies can't be updated any more. Make a new key pair and publish with it; each friend uninstalls (keeping their configuration) and reinstalls with the README's command.
