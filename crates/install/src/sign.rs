//! Signatures (`SPEC.md` §6.3; ADR 0020): every signature this app makes or checks is minisign,
//! with the release key built into the GUI and the helper. A trusted comment names the release
//! and the file it signs: `version=0.5.0 file=input-configurator-0.5.0.tar.gz`, so a signature
//! can't be moved to another file or passed off for another release.

use crate::Result;

/// The release key's public half (`build.rs`): the tracked key, or a test build's.
pub const PUBLIC_KEY: &str = env!("IC_PUBLIC_KEY");

/// Whether this build can check releases at all (a build made before the key existed can't).
pub fn has_key() -> bool {
    minisign_verify::PublicKey::from_base64(PUBLIC_KEY).is_ok()
}

/// Checks `data` against `sig` with the built-in key, then that the trusted comment names
/// `file`; returns the release version it names.
pub fn verify(file: &str, data: &[u8], sig: &str) -> Result<String> {
    verify_with(PUBLIC_KEY, file, data, sig)
}

pub(crate) fn verify_with(key: &str, file: &str, data: &[u8], sig: &str) -> Result<String> {
    let pk = minisign_verify::PublicKey::from_base64(key)
        .map_err(|_| "this build of the app has no release key, so it can't check updates")?;
    let sig = minisign_verify::Signature::decode(sig)
        .map_err(|_| format!("{file}: the signature file can't be read"))?;
    pk.verify(data, &sig, false).map_err(|_| {
        format!("{file}: the signature doesn't match: the download is damaged or isn't from us")
    })?;
    let comment = sig.trusted_comment();
    if field(comment, "file").as_deref() != Some(file) {
        return Err(format!("{file}: the signature is for another file"));
    }
    field(comment, "version").ok_or_else(|| format!("{file}: the signature names no release"))
}

/// `key=value` in a trusted comment.
pub fn field(comment: &str, key: &str) -> Option<String> {
    comment
        .split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
        .map(str::to_owned)
}

/// The trusted comment a release signs `file` with (`cargo xtask release`).
pub fn comment(version: &str, file: &str) -> String {
    format!("version={version} file={file}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A test key pair: (public base64, secret key).
    pub fn keypair() -> (String, minisign::SecretKey) {
        let kp = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        (kp.pk.to_base64(), kp.sk)
    }

    pub fn sign(sk: &minisign::SecretKey, data: &[u8], trusted: &str) -> String {
        minisign::sign(None, sk, data, Some(trusted), Some("test"))
            .unwrap()
            .into_string()
    }

    #[test]
    fn a_signature_names_its_file_and_release() {
        let (pk, sk) = keypair();
        let sig = sign(&sk, b"data", &comment("0.5.0", "a.tar.gz"));
        assert_eq!(
            verify_with(&pk, "a.tar.gz", b"data", &sig),
            Ok("0.5.0".into())
        );
        assert!(verify_with(&pk, "a.tar.gz", b"datA", &sig).is_err());
        assert!(
            verify_with(&pk, "b.tar.gz", b"data", &sig)
                .unwrap_err()
                .contains("another file")
        );
        let (other, _) = keypair();
        assert!(verify_with(&other, "a.tar.gz", b"data", &sig).is_err());
        assert!(verify_with("", "a.tar.gz", b"data", &sig).is_err());
    }
}
