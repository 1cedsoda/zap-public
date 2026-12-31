//! The signature of a person under a release, made and checked by `ssh-keygen` of OpenSSH: the keys people have for Git
//! already, also on a security key, and a passphrase is asked for by the program that knows it.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::refused;
use crate::cli::error::CliError;

const PROGRAM: &str = "ssh-keygen";
/// What the signature is for: one made for a commit or a login is none for a release.
const NAMESPACE: &str = "zap-release";
/// The name `ssh-keygen` finds the keys of a role by.
const SIGNER: &str = "approver";
/// The trailer of a commit and of a tag.
const TRAILER: &str = "Release-approval: ";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";

/// One role's yes to a manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Approval {
    pub role: String,
    /// The name and address in Git of who signed; it is signed, too.
    pub by: String,
    pub on: String,
    /// An SSH signature without its first and last line, in one.
    signature: String,
}

fn failed(e: std::io::Error) -> CliError {
    CliError::at(Path::new(PROGRAM), e)
}

/// A directory of its own for what `ssh-keygen` wants as files, gone afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, CliError> {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|e| refused("release.key", e.to_string()))?;
        let name = format!("zap-release-{:016x}", u64::from_le_bytes(random));
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).map_err(|e| CliError::at(&dir, e))?;
        Ok(Scratch(dir))
    }

    fn file(&self, name: &str, text: &str) -> Result<PathBuf, CliError> {
        let path = self.0.join(name);
        fs::write(&path, text).map_err(|e| CliError::at(&path, e))?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Approval {
    /// The approval in a line of a message.
    pub fn read(line: &str) -> Option<Approval> {
        serde_json::from_str(line.strip_prefix(TRAILER)?).ok()
    }

    pub fn trailer(&self) -> String {
        format!("{TRAILER}{}", serde_json::to_string(self).unwrap_or_default())
    }

    /// What is signed: every word that says what somebody said yes to.
    fn statement(&self, (tag, manifest): (&str, &str)) -> String {
        let Approval { role, by, on, .. } = self;
        format!("zap release 1\nrelease {tag}\nmanifest {manifest}\nrole {role}\nby {by}\non {on}\n")
    }

    /// Signs the manifest of `of` (the tag and the checksum) with the private key in `key`, or with the one an SSH agent
    /// has for the public key there.
    pub fn sign(role: &str, by: &str, on: &str, of: (&str, &str), key: &Path) -> Result<Approval, CliError> {
        let mut approval = Approval {
            role: role.to_owned(),
            by: by.to_owned(),
            on: on.to_owned(),
            signature: String::new(),
        };
        let mut signing = Command::new(PROGRAM)
            .args(["-q", "-Y", "sign", "-n", NAMESPACE, "-f"])
            .arg(key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        if let Some(mut input) = signing.stdin.take() {
            input
                .write_all(approval.statement(of).as_bytes())
                .map_err(failed)?;
        }
        let done = signing.wait_with_output().map_err(failed)?;
        let text = String::from_utf8_lossy(&done.stdout);
        let lines = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("-----"));
        approval.signature = lines.collect();
        if !done.status.success() || approval.signature.is_empty() {
            let why = format!("`{PROGRAM}` signed nothing with `{}`", key.display());
            return Err(refused("release.key", why));
        }
        Ok(approval)
    }

    /// Whether one of `keys` signed this for the release `tag` with that manifest.
    pub fn holds(&self, tag: &str, manifest: &str, keys: &[String]) -> Result<bool, CliError> {
        let is_line = |text: &str| !text.contains(['\n', '\r']);
        if keys.is_empty() || ![&self.role, &self.by, &self.on].into_iter().all(|t| is_line(t)) {
            return Ok(false);
        }
        let scratch = Scratch::new()?;
        let line = |key: &String| format!("{SIGNER} namespaces=\"{NAMESPACE}\" {key}\n");
        let allowed = scratch.file("allowed", &keys.iter().map(line).collect::<String>())?;
        let signature = scratch.file("signature", &format!("{BEGIN}\n{}\n{END}\n", self.signature))?;
        let mut check = Command::new(PROGRAM)
            .args(["-q", "-Y", "verify", "-n", NAMESPACE, "-I", SIGNER, "-f"])
            .arg(&allowed)
            .arg("-s")
            .arg(&signature)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        if let Some(mut input) = check.stdin.take() {
            // It ends without reading where the signature is none.
            let _ = input.write_all(self.statement((tag, manifest)).as_bytes());
        }
        Ok(check.wait().map_err(failed)?.success())
    }
}
