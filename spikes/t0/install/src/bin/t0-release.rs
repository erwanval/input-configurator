//! Spike T0 release tool (stands in for ROADMAP T9's release job):
//!   t0-release keygen <dir>                 spike key pair (unencrypted, never a real key)
//!   t0-release pack <key> <out> <version> <helper-version> <gui> <service> <helper> <rule> <icon>
//!   t0-release publish <mock-root> <out> <version> <notes>   writes the mock GitHub API files
//!   t0-release tamper <file>                flips one byte in the payload (bad-signature test)

use std::path::{Path, PathBuf};

use t0_install::{ASSET, HELPER, ICON, Payload, REPO, RULE, SERVICE};

fn die(msg: impl std::fmt::Display) -> ! {
    eprintln!("t0-release: {msg}");
    std::process::exit(1)
}

fn read(p: &str) -> Vec<u8> {
    std::fs::read(p).unwrap_or_else(|e| die(format!("{p}: {e}")))
}

fn sign(sk: &minisign::SecretKey, data: &[u8], trusted: &str) -> String {
    minisign::sign(None, sk, data, Some(trusted), Some("spike T0 signature")).unwrap_or_else(|e| die(e)).into_string()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("keygen") => {
            let dir = PathBuf::from(&a[1]);
            std::fs::create_dir_all(&dir).unwrap();
            let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
            std::fs::write(dir.join("spike.key"), kp.sk.to_box(Some("spike T0 key, not a release key")).unwrap().into_string()).unwrap();
            std::fs::write(dir.join("spike.pub"), kp.pk.to_base64()).unwrap();
            println!("{}", kp.pk.to_base64());
        }
        Some("pack") if a.len() == 10 => {
            let sk = minisign::SecretKeyBox::from_string(&String::from_utf8(read(&a[1])).unwrap()).unwrap().into_unencrypted_secret_key().unwrap_or_else(|e| die(e));
            let (out, version, hv) = (Path::new(&a[2]), &a[3], &a[4]);
            let helper = read(&a[7]);
            let rule = read(&a[8]);
            let files = vec![
                ("VERSION".to_string(), format!("{version}\n").into_bytes()),
                (SERVICE.to_string(), read(&a[6])),
                (format!("{HELPER}.minisig"), sign(&sk, &helper, &format!("input-configurator helper-version={hv}")).into_bytes()),
                (HELPER.to_string(), helper),
                (format!("{RULE}.minisig"), sign(&sk, &rule, "input-configurator udev-rule").into_bytes()),
                (RULE.to_string(), rule),
                (ICON.to_string(), read(&a[9])),
            ];
            let single = Payload::join(&read(&a[5]), &files).unwrap_or_else(|e| die(e));
            std::fs::create_dir_all(out).unwrap();
            let f = out.join(ASSET);
            std::fs::write(&f, &single).unwrap();
            std::fs::write(out.join(format!("{ASSET}.minisig")), sign(&sk, &single, &format!("input-configurator version={version}"))).unwrap();
            println!("{} ({} bytes)", f.display(), single.len());
        }
        Some("publish") if a.len() == 5 => {
            let (root, out, version, notes) = (Path::new(&a[1]), Path::new(&a[2]), &a[3], &a[4]);
            let dl = root.join("download").join(version);
            std::fs::create_dir_all(&dl).unwrap();
            for n in [ASSET.to_string(), format!("{ASSET}.minisig")] {
                std::fs::copy(out.join(&n), dl.join(&n)).unwrap_or_else(|e| die(format!("{n}: {e}")));
            }
            let base = std::env::var("IC_T0_API").unwrap_or_else(|_| t0_install::DEFAULT_API.to_owned());
            let json = serde_json::json!({
                "tag_name": format!("v{version}"),
                "name": format!("Input Configurator {version}"),
                "body": notes,
                "assets": [
                    {"name": ASSET, "browser_download_url": format!("{base}/download/{version}/{ASSET}")},
                    {"name": format!("{ASSET}.minisig"), "browser_download_url": format!("{base}/download/{version}/{ASSET}.minisig")},
                ]
            });
            let api = root.join("repos").join(REPO).join("releases");
            std::fs::create_dir_all(&api).unwrap();
            std::fs::write(api.join("latest"), serde_json::to_string_pretty(&json).unwrap()).unwrap();
            println!("published {version} under {}", root.display());
        }
        Some("tamper") if a.len() == 2 => {
            let mut d = read(&a[1]);
            let i = d.len() / 2;
            d[i] ^= 0xff;
            std::fs::write(&a[1], d).unwrap();
        }
        _ => die("usage: see the comment at the top of t0-release.rs"),
    }
}
