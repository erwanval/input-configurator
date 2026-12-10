//! Releases (ADR 0020, ADR 0023): built in the old-glibc container, checked, signed on the
//! author's machine, then published to the source repository's GitHub Releases.
//!
//! Every build also lands in the release mock, `target/release-mock/`, laid out like GitHub's
//! API, which layer 5 serves inside the test VMs (ADR 0012): `releases/v<version>.json` (a
//! test copies the one it wants to `repos/test/releases/latest`) and `download/v<version>/`.
//! A real release goes to its own part, `real/`, with the latest published release next to it
//! (`real/new` and `real/previous` name them), for `system-tests/30-release.sh`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Result, cargo, cargo_output, root};

pub const HELP: &str = "\
  release-key      create the release key pair, once (ADR 0020): the secret key, encrypted
                   with a passphrase, in ~/.minisign/input-configurator.key (or
                   $IC_RELEASE_KEY); the public half in data/release/minisign.pub
  release <version>
                   build, check and sign a release (ADR 0020) from a clean tree tagged
                   v<version>; asks for the key's passphrase. The result goes to
                   target/release-build/real/out/<version>/ and to the release mock, with
                   the latest published release; then `test 5 --only 30` tests both
  publish <version>
                   publish what `release <version>` built to the source repository's GitHub
                   Releases (ADR 0023), after a confirmation
  release-test <version> [--broken]
                   the same build with a test key and IC_TEST_VERSION=<version>, into the
                   release mock only (layer 5); --broken ships a service that exits at once
";

/// The port the mock is served on inside the VMs.
pub const MOCK_PORT: u16 = 8765;
/// What test builds check for updates.
pub fn mock_url() -> String {
    format!("http://127.0.0.1:{MOCK_PORT}/repos/test/releases/latest")
}

const SERVICE: &str = "input-configurator-service";
const GUI: &str = "input-configurator";
const HELPER: &str = "input-configurator-helper";
const MUSL: &str = "x86_64-unknown-linux-musl";

/// Test features no release may contain (ADR 0012, 0019, 0020).
const TEST_FEATURES: &[&str] = &["simulated-devices", "test-hooks", "trace-input", "mcp"];

/// The libraries the service and the GUI may need (ADR 0010).
const GLIBC_LIBS: &[&str] = &[
    "libc.so.6",
    "libm.so.6",
    "libdl.so.2",
    "libpthread.so.0",
    "librt.so.1",
    "ld-linux-x86-64.so.2",
    "libgcc_s.so.1",
];
const NEWEST_GLIBC: (u32, u32) = (2, 28);

fn release_dir() -> PathBuf {
    root().join("target/release-build")
}

pub fn mock_dir() -> PathBuf {
    root().join("target/release-mock")
}

fn secret_key() -> PathBuf {
    std::env::var_os("IC_RELEASE_KEY")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".minisign/input-configurator.key"))
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn public_key_file() -> PathBuf {
    root().join("data/release/minisign.pub")
}

/// The key line of a `.pub` file, if it has one.
fn key_line(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()?
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("untrusted comment:"))
        .map(str::to_owned)
}

// ---------------------------------------------------------------------------------------------
// Entry points

/// `cargo xtask release-key`.
pub fn key() -> Result {
    let secret = secret_key();
    if key_line(&public_key_file()).is_some() {
        return Err(format!(
            "{} already holds a key: a new one would break the update chain (ADR 0020, rotation)",
            public_key_file().display()
        ));
    }
    ic_release(&[
        "keygen",
        &public_key_file().to_string_lossy(),
        &secret.to_string_lossy(),
    ])?;
    eprintln!(
        "xtask: keep an offline backup of {} and its passphrase; commit data/release/minisign.pub",
        secret.display()
    );
    Ok(())
}

/// `cargo xtask release <version>`.
pub fn release(version: &str) -> Result {
    for var in ["IC_TEST_PUBLIC_KEY", "IC_TEST_VERSION"] {
        if std::env::var_os(var).is_some() {
            return Err(format!(
                "{var} is set: a release never carries a test setting"
            ));
        }
    }
    let workspace = workspace_version()?;
    if workspace != version {
        return Err(format!(
            "Cargo.toml says version {workspace}, not {version}"
        ));
    }
    let dirty = git(&["status", "--porcelain"])?;
    if !dirty.trim().is_empty() {
        return Err("the working tree isn't clean".into());
    }
    let tags = git(&["tag", "--points-at", "HEAD"])?;
    if !tags.lines().any(|t| t.trim() == format!("v{version}")) {
        return Err(format!("HEAD has no tag v{version}"));
    }
    if key_line(&public_key_file()).is_none() {
        return Err("data/release/minisign.pub holds no key yet: `cargo xtask release-key`".into());
    }
    if !secret_key().is_file() {
        return Err(format!("no secret key at {}", secret_key().display()));
    }
    let notes = changelog_notes(version)?;
    let url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        repository()?
    );
    let kind = release_dir().join("real");
    let stage = build(&kind, version, &[("IC_RELEASES_URL", url.as_str())])?;
    check_reproducible_helper(&kind, &stage, &[("IC_RELEASES_URL", url.as_str())])?;
    let out = kind.join("out").join(version);
    let _ = fs::remove_dir_all(&out);
    ic_release(&[
        "assemble",
        &stage.to_string_lossy(),
        version,
        &secret_key().to_string_lossy(),
        &public_key_file().to_string_lossy(),
        &out.to_string_lossy(),
    ])?;
    fs::write(out.join("notes.md"), &notes).map_err(|e| e.to_string())?;
    let real = mock_dir().join("real");
    let _ = fs::remove_dir_all(&real);
    to_mock(&out, version, &notes, "real/")?;
    fs::write(real.join("new"), version).map_err(|e| e.to_string())?;
    previous_to_mock(version, &real);
    eprintln!(
        "xtask: release {version} is in {}. Test it in the VMs: `cargo xtask test 5 --only 30`, \
         then `cargo xtask publish {version}`.",
        out.display()
    );
    Ok(())
}

/// `cargo xtask publish <version>`.
pub fn publish(version: &str) -> Result {
    let out = release_dir().join("real/out").join(version);
    let archive = out.join(format!("input-configurator-{version}.tar.gz"));
    let sig = out.join(format!("input-configurator-{version}.tar.gz.minisig"));
    let notes = out.join("notes.md");
    for f in [&archive, &sig, &notes] {
        if !f.is_file() {
            return Err(format!(
                "{} is missing: run `cargo xtask release {version}` first",
                f.display()
            ));
        }
    }
    let repo = repository()?;
    eprintln!(
        "xtask: publish v{version} to {repo}'s GitHub Releases, with\n  {}\n  {}\nand the notes in {}?\nType `yes` to publish:",
        archive.display(),
        sig.display(),
        notes.display()
    );
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if answer.trim() != "yes" {
        return Err("not published".into());
    }
    let status = Command::new("gh")
        .args(["release", "create", &format!("v{version}"), "--verify-tag"])
        .arg("--title")
        .arg(format!("Input Configurator {version}"))
        .arg("--notes-file")
        .arg(&notes)
        .arg(&archive)
        .arg(&sig)
        .current_dir(root())
        .status()
        .map_err(|e| format!("gh: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("gh release create failed ({status})"))
    }
}

/// `cargo xtask release-test <version> [--broken]`.
pub fn release_test(args: &[&str]) -> Result {
    let (version, broken) = match args {
        [v] => (*v, false),
        [v, "--broken"] => (*v, true),
        _ => return Err("release-test <version> [--broken]".into()),
    };
    let key_dir = release_dir().join("test-key");
    let public = key_dir.join("minisign.pub");
    let secret = key_dir.join("minisign.key");
    if !secret.is_file() {
        fs::create_dir_all(&key_dir).map_err(|e| e.to_string())?;
        ic_release(&[
            "keygen",
            &public.to_string_lossy(),
            &secret.to_string_lossy(),
            "--unencrypted",
        ])?;
    }
    let test_key = key_line(&public).ok_or("the test key has no public half")?;
    let url = mock_url();
    let env = [
        ("IC_TEST_PUBLIC_KEY", test_key.as_str()),
        ("IC_TEST_VERSION", version),
        ("IC_RELEASES_URL", url.as_str()),
    ];
    let kind = release_dir().join("test");
    let stage = build(&kind, version, &env)?;
    if broken {
        // A service that dies at start: the update must roll back by itself.
        fs::write(
            stage.join(SERVICE),
            "#!/bin/sh\necho 'broken test release' >&2\nexit 1\n",
        )
        .map_err(|e| e.to_string())?;
    }
    let out = kind.join("out").join(version);
    let _ = fs::remove_dir_all(&out);
    ic_release(&[
        "assemble",
        &stage.to_string_lossy(),
        version,
        &secret.to_string_lossy(),
        &public.to_string_lossy(),
        &out.to_string_lossy(),
        "--unencrypted",
    ])?;
    let notes = if broken {
        format!("Test release {version} (broken: its service exits at once).")
    } else {
        format!("Test release {version}.")
    };
    to_mock(&out, version, &notes, "")
}

// ---------------------------------------------------------------------------------------------
// Building

fn toolchain() -> Result<String> {
    let text = fs::read_to_string(root().join("rust-toolchain.toml")).map_err(|e| e.to_string())?;
    text.lines()
        .find_map(|l| l.trim().strip_prefix("channel = "))
        .map(|v| v.trim_matches('"').to_owned())
        .ok_or_else(|| "rust-toolchain.toml has no channel".into())
}

/// The build image for this toolchain, built if missing.
fn image() -> Result<(String, String)> {
    let tc = toolchain()?;
    let image = format!("localhost/ic-build:alma8-{tc}");
    let exists = Command::new("podman")
        .args(["image", "exists", &image])
        .status()
        .map_err(|e| format!("podman: {e}"))?;
    if !exists.success() {
        eprintln!("xtask: building the {image} image");
        run(Command::new("podman")
            .args(["build", "--build-arg"])
            .arg(format!("TOOLCHAIN={tc}"))
            .args(["-t", &image])
            .arg(root().join("tools/release")))?;
    }
    Ok((image, tc))
}

/// Runs `script` in the build container, with the source at `/src` and `env` set.
fn in_container(target: &str, env: &[(&str, &str)], script: &str) -> Result {
    let (image, tc) = image()?;
    let registry = release_dir().join("cargo-registry");
    fs::create_dir_all(&registry).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("podman");
    cmd.args(["run", "--rm", "--security-opt", "label=disable"])
        .arg("-v")
        .arg(format!("{}:/src", root().display()))
        .arg("-v")
        .arg(format!("{}:/opt/cargo/registry", registry.display()))
        .arg("-e")
        .arg(format!("RUSTUP_TOOLCHAIN={tc}"))
        .arg("-e")
        .arg(format!("CARGO_TARGET_DIR=/src/{target}"));
    for (k, v) in env {
        cmd.arg("-e").arg(format!("{k}={v}"));
    }
    cmd.args(["-w", "/src", &image, "sh", "-ec", script]);
    run(&mut cmd)
}

/// Builds the three binaries for `version` and stages the release folder; returns it.
fn build(kind: &Path, version: &str, env: &[(&str, &str)]) -> Result<PathBuf> {
    let target = kind.join("target");
    let rel = target
        .strip_prefix(root())
        .map_err(|_| "the build folder is outside the workspace")?
        .to_string_lossy()
        .into_owned();
    eprintln!("xtask: building {version} in the AlmaLinux 8 container");
    // Each binary in its own Cargo command, so features never merge (ADR 0013).
    in_container(
        &rel,
        env,
        &format!(
            "cargo build --release --locked -p {SERVICE}\n\
             cargo build --release --locked -p {GUI}\n\
             cargo build --release --locked -p {HELPER} --target {MUSL}"
        ),
    )?;
    let stage = kind.join("stage").join(version);
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    for (from, name) in [
        (target.join("release").join(SERVICE), SERVICE),
        (target.join("release").join(GUI), GUI),
        (target.join(MUSL).join("release").join(HELPER), HELPER),
        (
            root().join("data/udev/70-input-configurator.rules"),
            "70-input-configurator.rules",
        ),
        (
            root().join("data/icons/input-configurator.svg"),
            "input-configurator.svg",
        ),
    ] {
        fs::copy(&from, stage.join(name)).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    check(&stage, env)?;
    Ok(stage)
}

/// The helper built a second time, in another folder, is the same file (ADR 0020).
fn check_reproducible_helper(kind: &Path, stage: &Path, env: &[(&str, &str)]) -> Result {
    let target = kind.join("target-helper-again");
    let _ = fs::remove_dir_all(&target);
    let rel = target
        .strip_prefix(root())
        .map_err(|_| "the build folder is outside the workspace")?
        .to_string_lossy()
        .into_owned();
    eprintln!("xtask: building the helper again, to compare");
    in_container(
        &rel,
        env,
        &format!("cargo build --release --locked -p {HELPER} --target {MUSL}"),
    )?;
    let again =
        fs::read(target.join(MUSL).join("release").join(HELPER)).map_err(|e| e.to_string())?;
    let first = fs::read(stage.join(HELPER)).map_err(|e| e.to_string())?;
    if again == first {
        eprintln!("xtask: check: the helper builds the same twice");
        Ok(())
    } else {
        Err("the helper's build isn't reproducible: two builds differ".into())
    }
}

// ---------------------------------------------------------------------------------------------
// Checks (ADR 0020)

fn check(stage: &Path, env: &[(&str, &str)]) -> Result {
    // No test feature, as cargo resolves them for each binary on its own.
    for pkg in [SERVICE, GUI, HELPER] {
        let tree = cargo_output(&["tree", "-p", pkg, "-e", "features", "--locked"])?;
        for f in TEST_FEATURES {
            let needle = format!("feature \"{f}\"");
            if tree.lines().any(|l| l.contains(&needle)) {
                return Err(format!("{pkg} is built with the test feature `{f}`"));
            }
        }
    }
    let service = output(Command::new(stage.join(SERVICE)).arg("--version"))?;
    if service.contains("build features") {
        return Err(format!(
            "the service was built with test features: {service}"
        ));
    }
    let want = env
        .iter()
        .find(|(k, _)| *k == "IC_TEST_VERSION")
        .map(|(_, v)| *v);
    if let Some(v) = want
        && !service.contains(v)
    {
        return Err(format!("the service says {service}, not version {v}"));
    }
    let helper = output(Command::new(stage.join(HELPER)).arg("--version"))?;
    if helper.contains("test build") {
        return Err(format!("the helper is a test build: {helper}"));
    }
    // The libraries and glibc symbols of the service and the GUI (ADR 0010).
    for (name, extra) in [(SERVICE, Some("libudev.so.1")), (GUI, None)] {
        let path = stage.join(name);
        for lib in needed(&path)? {
            if !GLIBC_LIBS.contains(&lib.as_str()) && Some(lib.as_str()) != extra {
                return Err(format!("{name} needs {lib}"));
            }
        }
        let newest = newest_glibc(&path)?;
        if newest > NEWEST_GLIBC {
            return Err(format!(
                "{name} needs GLIBC_{}.{}, newer than {}.{}",
                newest.0, newest.1, NEWEST_GLIBC.0, NEWEST_GLIBC.1
            ));
        }
    }
    // The helper is static: no interpreter, no library.
    let path = stage.join(HELPER);
    let headers = output(Command::new("readelf").arg("-lW").arg(&path))?;
    if headers.contains("INTERP") || !needed(&path)?.is_empty() {
        return Err("the helper isn't a static binary".into());
    }
    eprintln!("xtask: checks passed (features, libraries, glibc ≤ 2.28, static helper)");
    Ok(())
}

fn needed(path: &Path) -> Result<Vec<String>> {
    let out = output(Command::new("readelf").arg("-dW").arg(path))?;
    Ok(out
        .lines()
        .filter(|l| l.contains("(NEEDED)"))
        .filter_map(|l| {
            let start = l.find('[')? + 1;
            let end = l.rfind(']')?;
            Some(l[start..end].to_owned())
        })
        .collect())
}

fn newest_glibc(path: &Path) -> Result<(u32, u32)> {
    let out = output(Command::new("objdump").arg("-T").arg(path))?;
    let mut newest = (0, 0);
    for word in out.split_whitespace() {
        let Some(v) = word.strip_prefix("GLIBC_") else {
            continue;
        };
        let v = v.trim_end_matches(')');
        let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        let ver = (it.next().unwrap_or(0), it.next().unwrap_or(0));
        newest = newest.max(ver);
    }
    Ok(newest)
}

// ---------------------------------------------------------------------------------------------
// The mock and the notes

/// Puts a built release into the mock: its files and its release JSON.
/// Puts a built release into the mock, under `part` (`""` or `"real/"`).
fn to_mock(out: &Path, version: &str, notes: &str, part: &str) -> Result {
    let archive = format!("input-configurator-{version}.tar.gz");
    let dl = mock_dir()
        .join(part)
        .join("download")
        .join(format!("v{version}"));
    let _ = fs::remove_dir_all(&dl);
    fs::create_dir_all(&dl).map_err(|e| e.to_string())?;
    for f in [archive.clone(), format!("{archive}.minisig")] {
        fs::copy(out.join(&f), dl.join(&f)).map_err(|e| format!("{f}: {e}"))?;
    }
    release_json(version, notes, part)
}

/// The mock's `releases/v<version>.json`, as GitHub's API describes a release.
fn release_json(version: &str, notes: &str, part: &str) -> Result {
    let archive = format!("input-configurator-{version}.tar.gz");
    let base = format!("http://127.0.0.1:{MOCK_PORT}/{part}download/v{version}");
    let json = format!(
        "{{\"tag_name\":\"v{version}\",\"body\":{},\"assets\":[\
         {{\"name\":\"{archive}\",\"browser_download_url\":\"{base}/{archive}\"}},\
         {{\"name\":\"{archive}.minisig\",\"browser_download_url\":\"{base}/{archive}.minisig\"}}]}}\n",
        json_string(notes)
    );
    let releases = mock_dir().join(part).join("releases");
    fs::create_dir_all(&releases).map_err(|e| e.to_string())?;
    fs::write(releases.join(format!("v{version}.json")), json).map_err(|e| e.to_string())?;
    eprintln!(
        "xtask: {version} is in the release mock ({})",
        mock_dir().display()
    );
    Ok(())
}

/// The latest published release, into the mock's `real/` part, so the VM test also updates
/// from it. Without one (the first release, or GitHub unreachable), the test is a first run.
fn previous_to_mock(version: &str, real: &Path) {
    match fetch_previous(version, real) {
        Ok(Some(previous)) => {
            eprintln!("xtask: published release {previous} is in the release mock too")
        }
        Ok(None) => eprintln!(
            "xtask: no published release before {version}: the VM test is a first run only"
        ),
        Err(e) => eprintln!(
            "xtask: warning: couldn't fetch the published release ({e}): the VM test is a \
             first run only"
        ),
    }
}

fn fetch_previous(version: &str, real: &Path) -> Result<Option<String>> {
    let gh = |args: &[&str]| output(Command::new("gh").args(args).current_dir(root()));
    // Without a tag: the latest release. It fails when there is none.
    let Ok(tag) = gh(&["release", "view", "--json", "tagName", "-q", ".tagName"]) else {
        return Ok(None);
    };
    let tag = tag.trim().to_owned();
    let Some(previous) = tag.strip_prefix('v').filter(|p| *p != version) else {
        return Ok(None);
    };
    let dl = real.join("download").join(&tag);
    fs::create_dir_all(&dl).map_err(|e| e.to_string())?;
    gh(&[
        "release",
        "download",
        &tag,
        "--dir",
        &dl.to_string_lossy(),
        "--pattern",
        "input-configurator-*.tar.gz*",
        "--clobber",
    ])?;
    let notes = gh(&["release", "view", &tag, "--json", "body", "-q", ".body"])?;
    release_json(previous, notes.trim(), "real/")?;
    fs::write(real.join("previous"), previous).map_err(|e| e.to_string())?;
    Ok(Some(previous.to_owned()))
}

fn json_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// `CHANGELOG.md`'s section for `version`: the lines under `## <version>` up to the next `## `.
fn changelog_notes(version: &str) -> Result<String> {
    let text = fs::read_to_string(root().join("CHANGELOG.md"))
        .map_err(|e| format!("CHANGELOG.md: {e}"))?;
    let mut lines = text
        .lines()
        .skip_while(|l| l.trim_start_matches('#').trim() != version || !l.starts_with("## "));
    if lines.next().is_none() {
        return Err(format!("CHANGELOG.md has no `## {version}` section"));
    }
    let notes: Vec<&str> = lines.take_while(|l| !l.starts_with("## ")).collect();
    let notes = notes.join("\n").trim().to_owned();
    if notes.is_empty() {
        return Err(format!("CHANGELOG.md's `## {version}` section is empty"));
    }
    Ok(notes)
}

// ---------------------------------------------------------------------------------------------
// Helpers

fn workspace_version() -> Result<String> {
    let text = fs::read_to_string(root().join("Cargo.toml")).map_err(|e| e.to_string())?;
    let mut in_package = false;
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            in_package = l == "[workspace.package]";
        } else if in_package && let Some(v) = l.strip_prefix("version = ") {
            return Ok(v.trim_matches('"').to_owned());
        }
    }
    Err("Cargo.toml has no [workspace.package] version".into())
}

/// `owner/name` of the source repository, which holds the releases (ADR 0023).
fn repository() -> Result<String> {
    let out = output(
        Command::new("gh")
            .args([
                "repo",
                "view",
                "--json",
                "nameWithOwner",
                "-q",
                ".nameWithOwner",
            ])
            .current_dir(root()),
    )?;
    let repo = out.trim().to_owned();
    if repo.is_empty() {
        return Err("gh doesn't know this repository".into());
    }
    Ok(repo)
}

fn git(args: &[&str]) -> Result<String> {
    output(Command::new("git").args(args).current_dir(root()))
}

fn ic_release(args: &[&str]) -> Result {
    let mut all = vec!["run", "-q", "--release", "-p", "ic-release", "--"];
    all.extend_from_slice(args);
    cargo(&all)
}

fn run(cmd: &mut Command) -> Result {
    let status = cmd.status().map_err(|e| format!("{cmd:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd:?} failed ({status})"))
    }
}

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{cmd:?} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_string("a \"b\"\n\\"), "\"a \\\"b\\\"\\n\\\\\"");
    }
}
