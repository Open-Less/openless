//! Machine-key encryption only. Plaintext crosses pipes/in-memory buffers, never
//! a temporary file, command argument, environment variable, or diagnostic.
//! CREDENTIALS_DIRECTORY is systemd's protected runtime credential mount, not
//! an application-managed plaintext fallback.
use openless_core::{BackendError, BackendErrorCode, SecretValue};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const LIMIT: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
fn failed() -> BackendError {
    BackendError::new(BackendErrorCode::Persistence,
        "Machine credential storage unavailable: install systemd-creds with user-scoped host-key support and provision the machine key, or use systemd LoadCredentialEncrypted=. No plaintext fallback is permitted")
}

pub(crate) struct MachineCredentials {
    directory: PathBuf,
    loaded: Option<PathBuf>,
    executable: OsString,
}
impl MachineCredentials {
    #[cfg(test)]
    pub(crate) fn with_executable(data: &Path, executable: &Path) -> Self {
        Self { executable: executable.as_os_str().to_owned(), ..Self::new(data) }
    }
    pub(crate) fn new(data: &Path) -> Self {
        Self {
            directory: data.join("credentials.encrypted"),
            loaded: std::env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from),
            executable: OsString::from("systemd-creds"),
        }
    }
    /// Verify user-scoped host-key encryption, not merely tool installation.
    /// Probe bytes cross pipes only; no credential or probe file is persisted.
    pub(crate) fn ensure_available(&self) -> Result<(), BackendError> {
        let name = "--name=openless-backend-probe";
        let probe = b"OpenLess backend availability probe";
        let encrypted = self.run(&["encrypt", "--user", "--with-key=host", "--no-ask-password", name, "-", "-"], probe.to_vec())?;
        let plain = self.run(&["decrypt", "--user", "--refuse-null", "--no-ask-password", name, "-", "-"], encrypted)?;
        if plain != probe { return Err(failed()); }
        Ok(())
    }
    fn name(service: &str, account: &str) -> String {
        // Length-prefix both fields: different service/account splits cannot alias.
        let mut hash = Sha256::new();
        hash.update((service.len() as u64).to_be_bytes());
        hash.update(service.as_bytes());
        hash.update((account.len() as u64).to_be_bytes());
        hash.update(account.as_bytes());
        let hex: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("openless-{hex}")
    }
    fn loaded_path(&self, name: &str) -> Option<PathBuf> {
        self.loaded.as_ref().map(|directory| directory.join(name))
    }
    pub(crate) fn read(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<SecretValue>, BackendError> {
        let name = Self::name(service, account);
        if let Some(path) = self.loaded_path(&name) {
            match bounded_file(&path) {
                Ok(bytes) => return decode(bytes).map(Some),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(failed()),
            }
        }
        let encrypted = match bounded_file(&self.directory.join(&name)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // Report a missing tool even for the first, empty store.
                self.run(&["--version"], vec![])?;
                return Ok(None);
            }
            Err(_) => return Err(failed()),
        };
        let bytes = self.run(
            &[
                "decrypt",
                "--user",
                "--refuse-null",
                "--no-ask-password",
                &format!("--name={name}"),
                "-",
                "-",
            ],
            encrypted,
        )?;
        decode(bytes).map(Some)
    }
    pub(crate) fn write(
        &self,
        service: &str,
        account: &str,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        let name = Self::name(service, account);
        // A systemd-loaded credential is immutable for this service invocation.
        // Never pretend to overwrite/delete it and resurrect it on the next read.
        if let Some(path) = self.loaded_path(&name) {
            match std::fs::symlink_metadata(path) {
                Ok(_) => return Err(BackendError::new(BackendErrorCode::Persistence,
                    "This credential is provisioned by systemd; update LoadCredentialEncrypted= and restart the service")),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
                Err(_) => return Err(failed()),
            }
        }
        let path = self.directory.join(&name);
        let Some(value) = value else {
            self.run(&["--version"], vec![])?;
            return match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err(failed()),
            };
        };
        let bytes = value.expose_secret().as_bytes();
        if bytes.len() > LIMIT {
            return Err(failed());
        }
        let encrypted = self.run(
            &[
                "encrypt",
                "--user",
                "--with-key=host",
                "--no-ask-password",
                &format!("--name={name}"),
                "-",
                "-",
            ],
            bytes.to_vec(),
        )?;
        if encrypted.is_empty() {
            return Err(failed());
        }
        std::fs::create_dir_all(&self.directory).map_err(|_| failed())?;
        // Only ciphertext reaches disk. Atomic replacement preserves the previous
        // value if encryption, writing, syncing or renaming fails.
        let mut temporary =
            tempfile::NamedTempFile::new_in(&self.directory).map_err(|_| failed())?;
        temporary.write_all(&encrypted).map_err(|_| failed())?;
        temporary.as_file().sync_all().map_err(|_| failed())?;
        temporary.persist(path).map_err(|_| failed())?;
        std::fs::File::open(&self.directory)
            .and_then(|file| file.sync_all())
            .map_err(|_| failed())?;
        Ok(())
    }
    fn run(&self, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, BackendError> {
        execute(&self.executable, args, input, TIMEOUT)
    }
}
fn decode(bytes: Vec<u8>) -> Result<SecretValue, BackendError> {
    String::from_utf8(bytes)
        .map(SecretValue::new)
        .map_err(|_| failed())
}
fn bounded_file(path: &Path) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}
fn execute(
    executable: &OsStr,
    args: &[&str],
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Vec<u8>, BackendError> {
    let deadline = Instant::now() + timeout;
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| failed())?;
    let pid = child.id();
    let mut stdin = child.stdin.take().ok_or_else(failed)?;
    let stdout = child.stdout.take().ok_or_else(failed)?;
    let (written_tx, written_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = written_tx.send(stdin.write_all(&input));
    });
    let (read_tx, read_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout.take((LIMIT + 1) as u64).read_to_end(&mut output);
        let _ = read_tx.send(result.map(|_| output));
    });
    let result = (|| {
        loop {
            if let Some(status) = child.try_wait().map_err(|_| failed())? {
                if !status.success() {
                    return Err(failed());
                }
                break;
            }
            if Instant::now() >= deadline {
                return Err(failed());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        written_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| failed())?
            .map_err(|_| failed())?;
        let bytes = read_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| failed())?
            .map_err(|_| failed())?;
        if bytes.len() > LIMIT {
            return Err(failed());
        }
        Ok(bytes)
    })();
    if result.is_err() {
        // Terminate the entire process group, then reap. No worker can commit a
        // late file write: the helper only ever sees pipes, never storage paths.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn store(path: &Path, executable: &str) -> MachineCredentials {
        MachineCredentials {
            directory: path.join("encrypted"),
            loaded: None,
            executable: executable.into(),
        }
    }
    #[test]
    fn identities_are_safe_and_unambiguous() {
        let name = MachineCredentials::name("a/b", "../secret");
        assert_eq!(name.len(), 73);
        assert!(!name.contains('/'));
        assert_ne!(
            MachineCredentials::name("ab", "c"),
            MachineCredentials::name("a", "bc")
        );
    }
    #[test]
    fn pipe_roundtrip_atomic_replace_delete_and_identity_binding() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let helper = temp.path().join("systemd-creds-fixture");
        // Protocol fixture, NOT encryption. Production delegates authenticated
        // machine encryption to systemd-creds, never to this test codec.
        std::fs::write(
            &helper,
            r#"#!/bin/sh
set -eu
case "$1" in
  --version) exit 0 ;;
  encrypt)
    test "$2" = --user
    test "$3" = --with-key=host
    test "$4" = --no-ask-password
    test "$6" = - && test "$7" = -
    printf '%s\n' "$5"
    base64 ;;
  decrypt)
    test "$2" = --user
    test "$3" = --refuse-null
    test "$4" = --no-ask-password
    test "$6" = - && test "$7" = -
    IFS= read -r name
    test "$name" = "$5"
    base64 -d ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
        let store = store(temp.path(), helper.to_str().unwrap());
        store.ensure_available().unwrap();
        assert!(store.read("test", "key").unwrap().is_none());
        for value in ["PRIVATE-one\nwith newline", "PRIVATE-two", ""] {
            store
                .write("test", "key", Some(&SecretValue::new(value)))
                .unwrap();
            assert_eq!(
                store.read("test", "key").unwrap().unwrap().expose_secret(),
                value
            );
            let files: Vec<_> = std::fs::read_dir(&store.directory)
                .unwrap()
                .map(|file| file.unwrap().path())
                .collect();
            assert_eq!(files.len(), 1, "no plaintext or leftover temporary files");
            assert!(!std::fs::read_to_string(&files[0])
                .unwrap()
                .contains("PRIVATE"));
        }
        let original = store
            .directory
            .join(MachineCredentials::name("test", "key"));
        let other = store
            .directory
            .join(MachineCredentials::name("test", "other"));
        std::fs::copy(&original, &other).unwrap();
        assert!(
            store.read("test", "other").is_err(),
            "renamed ciphertext must not cross account identities"
        );
        std::fs::write(&other, "corrupt-ciphertext").unwrap();
        assert!(store.read("test", "other").is_err());
        store.write("test", "key", None).unwrap();
        assert!(store.read("test", "key").unwrap().is_none());
        store.write("test", "key", None).unwrap();
    }
    #[test]
    fn installed_tool_without_working_host_key_is_not_available() {
        let temp = tempfile::tempdir().unwrap();
        // --version (and even encrypt) may exit successfully without providing
        // usable encryption/decryption. A successful round trip is required.
        let store = store(temp.path(), "/bin/true");
        assert!(store.ensure_available().is_err());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }
    #[test]
    fn missing_tool_never_creates_plaintext_or_claims_empty_store() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), "/nonexistent/openless-systemd-creds");
        assert!(store.read("test", "key").is_err());
        assert!(store
            .write("test", "key", Some(&SecretValue::new("PRIVATE")))
            .is_err());
        assert!(store.write("test", "key", None).is_err());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }
    #[test]
    fn loaded_credentials_are_read_only_and_require_no_tool() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = store(temp.path(), "/missing");
        store.loaded = Some(temp.path().to_owned());
        std::fs::write(
            temp.path().join(MachineCredentials::name("test", "key")),
            "in-memory-systemd-mount-fixture",
        )
        .unwrap();
        assert_eq!(
            store.read("test", "key").unwrap().unwrap().expose_secret(),
            "in-memory-systemd-mount-fixture"
        );
        assert!(store.write("test", "key", None).is_err());
        assert!(store
            .write("test", "key", Some(&SecretValue::new("replacement")))
            .is_err());
    }
    #[test]
    fn failed_encryption_preserves_existing_ciphertext() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), "/bin/false");
        std::fs::create_dir_all(&store.directory).unwrap();
        let path = store
            .directory
            .join(MachineCredentials::name("test", "key"));
        std::fs::write(&path, "original-ciphertext").unwrap();
        assert!(store
            .write("test", "key", Some(&SecretValue::new("PRIVATE")))
            .is_err());
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "original-ciphertext"
        );
    }
    #[test]
    fn process_failure_timeout_and_output_limits_are_bounded_and_redacted() {
        assert!(!execute(
            OsStr::new("/bin/sh"),
            &["-c", "echo PRIVATE >&2; exit 1"],
            vec![],
            TIMEOUT
        )
        .unwrap_err()
        .message
        .contains("PRIVATE"));
        let start = Instant::now();
        assert!(execute(
            OsStr::new("/bin/sh"),
            &["-c", "sleep 30"],
            vec![],
            Duration::from_millis(50)
        )
        .is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(execute(
            OsStr::new("/bin/sh"),
            &["-c", "head -c 1048577 /dev/zero"],
            vec![],
            TIMEOUT
        )
        .is_err());
    }
    #[test]
    fn invalid_or_oversized_loaded_secret_is_not_ignored() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = store(temp.path(), "/bin/true");
        store.loaded = Some(temp.path().to_owned());
        let path = temp.path().join(MachineCredentials::name("s", "k"));
        std::fs::write(&path, [255]).unwrap();
        assert!(store.read("s", "k").is_err());
        std::fs::write(&path, vec![0; LIMIT + 1]).unwrap();
        assert!(store.read("s", "k").is_err());
    }
}
