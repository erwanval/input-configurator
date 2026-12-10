//! `ic-release`: the signing half of `cargo xtask release` (ADR 0020), apart from xtask so that
//! xtask stays on the standard library. Never shipped.
//!
//! - `keygen <public-out> <secret-out> [--unencrypted]`: a new Ed25519 key pair. The secret key
//!   is encrypted with a passphrase (minisign's prompt) unless `--unencrypted` (test keys only).
//! - `assemble <folder> <version> <secret-key> <public-key-file> <out-dir> [--unencrypted]`: the
//!   folder holds the binaries, the udev rule and the icon; this signs the helper and the rule,
//!   writes `manifest.toml`, packs `input-configurator-<version>.tar.gz` into `out-dir`, signs
//!   it, and checks every signature with the public key the binaries were built with.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use ic_install::manifest::Manifest;
use ic_install::{archive, names, sign};
use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKey};

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match args.as_slice() {
        ["keygen", public, secret, rest @ ..] => keygen(
            Path::new(public),
            Path::new(secret),
            rest == ["--unencrypted"],
        ),
        ["assemble", dir, version, secret, public, out, rest @ ..] => assemble(
            Path::new(dir),
            version,
            Path::new(secret),
            Path::new(public),
            Path::new(out),
            rest == ["--unencrypted"],
        ),
        _ => Err("usage: ic-release keygen <public-out> <secret-out> [--unencrypted]\n       \
                  ic-release assemble <folder> <version> <secret-key> <public-key-file> <out-dir> [--unencrypted]"
            .into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ic-release: {e}");
            ExitCode::FAILURE
        }
    }
}

fn keygen(public: &Path, secret: &Path, unencrypted: bool) -> Result {
    if secret.exists() {
        return Err(format!(
            "{} already exists: a new key would break the update chain",
            secret.display()
        ));
    }
    if let Some(dir) = secret.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let kp = if unencrypted {
        KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)
    } else {
        // `None`: minisign asks for the passphrase twice.
        KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, None)
    }
    .map_err(|e| format!("key generation: {e}"))?;
    let sk_box = kp
        .sk
        .to_box(Some("Input Configurator release key"))
        .map_err(|e| e.to_string())?;
    let pk_box = kp.pk.to_box().map_err(|e| e.to_string())?;
    write_private(secret, sk_box.to_string().as_bytes())?;
    fs::write(public, pk_box.to_string()).map_err(|e| format!("{}: {e}", public.display()))?;
    eprintln!(
        "ic-release: secret key in {}, public key in {}",
        secret.display(),
        public.display()
    );
    Ok(())
}

/// A file only its owner can read.
fn write_private(path: &Path, data: &[u8]) -> Result {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(data)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn load_secret(path: &Path, unencrypted: bool) -> Result<SecretKey> {
    if unencrypted {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        minisign::SecretKeyBox::from_string(&text)
            .and_then(|b| b.into_unencrypted_secret_key())
            .map_err(|e| format!("{}: {e}", path.display()))
    } else {
        // `None`: minisign asks for the passphrase.
        SecretKey::from_file(path, None).map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn sign_file(sk: &SecretKey, data: &[u8], version: &str, file: &str) -> Result<String> {
    let sig = minisign::sign(
        None,
        sk,
        data,
        Some(&sign::comment(version, file)),
        Some("signature from the Input Configurator release key"),
    )
    .map_err(|e| format!("signing {file}: {e}"))?;
    Ok(sig.into_string())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, data: &[u8]) -> Result {
    fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

fn assemble(
    dir: &Path,
    version: &str,
    secret: &Path,
    public: &Path,
    out: &Path,
    unencrypted: bool,
) -> Result {
    let pk_text = fs::read_to_string(public).map_err(|e| format!("{}: {e}", public.display()))?;
    let pk_line = pk_text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("untrusted comment:"))
        .ok_or_else(|| format!("{} holds no public key", public.display()))?;
    let pk = PublicKey::from_base64(pk_line).map_err(|e| format!("{}: {e}", public.display()))?;
    let sk = load_secret(secret, unencrypted)?;

    for file in [names::HELPER, names::RULE] {
        let data = read(&dir.join(file))?;
        let sig = sign_file(&sk, &data, version, file)?;
        write(&dir.join(format!("{file}.minisig")), sig.as_bytes())?;
    }
    let m = Manifest::of_folder(dir, version, ic_helper_proto::PROTOCOL, ic_model::VERSION)?;
    write(&dir.join(names::MANIFEST), m.to_text().as_bytes())?;

    let archive_name = names::archive(version);
    let data = archive::pack(dir, version)?;
    let sig = sign_file(&sk, &data, version, &archive_name)?;
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    write(&out.join(&archive_name), &data)?;
    write(&out.join(format!("{archive_name}.minisig")), sig.as_bytes())?;

    // Every signature checks with the key the binaries carry, as the app and the helper will.
    for (file, data, sig) in [
        (
            names::HELPER.to_owned(),
            read(&dir.join(names::HELPER))?,
            fs::read_to_string(dir.join(names::HELPER_SIG)).map_err(|e| e.to_string())?,
        ),
        (
            names::RULE.to_owned(),
            read(&dir.join(names::RULE))?,
            fs::read_to_string(dir.join(names::RULE_SIG)).map_err(|e| e.to_string())?,
        ),
        (archive_name.clone(), data, sig),
    ] {
        let sig_box = minisign::SignatureBox::from_string(&sig).map_err(|e| e.to_string())?;
        minisign::verify(
            &pk,
            &sig_box,
            std::io::Cursor::new(&data),
            true,
            false,
            false,
        )
        .map_err(|e| format!("{file}: doesn't check with {}: {e}", public.display()))?;
    }
    eprintln!(
        "ic-release: {} and its signature in {}",
        archive_name,
        out.display()
    );
    Ok(())
}
