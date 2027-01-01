//! Browser wire authentication and durable storage for the three desktop hosts.
//! The Core owns authentication, revocation and short-code lifetimes.
use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use http::{header, HeaderMap, HeaderValue, StatusCode};
use openless_core::{
    domains::{PairedBrowser, BROWSER_PAIRING_LIFETIME_SECS},
    BackendError, BackendErrorCode, RemoteAuthResult, RemoteInputApi, SecretValue, SessionId,
};
use serde::Deserialize;

const COOKIE_NAME: &str = "__Host-ol_remote_device";
const TRUSTED_DEVICES_FILE: &str = "remote-input-trusted-devices-v1.json";
const MAX_TRUSTED_DEVICES_BYTES: u64 = 16 * 1024;

fn browser_cookie(headers: &HeaderMap) -> Option<SecretValue> {
    let mut tokens = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|values| values.split(';'))
        .filter_map(|part| part.trim().split_once('='))
        .filter_map(|(name, value)| (name == COOKIE_NAME).then_some(value));
    let value = tokens.next()?;
    (tokens.next().is_none() && value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| SecretValue::new(value))
}

fn new_pairing_cookie() -> Option<(SecretValue, HeaderValue)> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    let token = SecretValue::new(hex::encode(bytes));
    let header = HeaderValue::from_str(&format!(
        "{COOKIE_NAME}={}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={BROWSER_PAIRING_LIFETIME_SECS}",
        token.expose_secret()
    )).ok()?;
    Some((token, header))
}

pub fn page_headers(request: &HeaderMap) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if browser_cookie(request).is_none() {
        if let Some((_, cookie)) = new_pairing_cookie() {
            headers.insert(header::SET_COOKIE, cookie);
        }
    }
    headers
}

/// Only the HTTPS page served by this listener can use browser pairing.
/// Native clients without an Origin can still present a one-time PIN.
pub fn websocket_cookie(
    request: &HeaderMap,
) -> Result<(Option<SecretValue>, Option<HeaderValue>), StatusCode> {
    let Some(origin) = request.get(header::ORIGIN) else {
        return Ok((None, None));
    };
    let origin = origin.to_str().map_err(|_| StatusCode::FORBIDDEN)?;
    let host = request
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::FORBIDDEN)?;
    let Some((scheme, authority)) = origin.split_once("://") else {
        return Err(StatusCode::FORBIDDEN);
    };
    if request.get_all(header::ORIGIN).iter().count() != 1
        || request.get_all(header::HOST).iter().count() != 1
        || !scheme.eq_ignore_ascii_case("https")
        || host.is_empty()
        || host.contains(['@', '/', '#', '?', '\\'])
        || !authority
            .strip_suffix(":443")
            .unwrap_or(authority)
            .eq_ignore_ascii_case(host.strip_suffix(":443").unwrap_or(host))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if let Some(token) = browser_cookie(request) {
        Ok((Some(token), None))
    } else if let Some((token, header)) = new_pairing_cookie() {
        Ok((Some(token), Some(header)))
    } else {
        Ok((None, None))
    }
}

#[derive(Deserialize)]
struct Hello {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    pin: String,
    #[serde(default)]
    partials: bool,
}

pub async fn authenticate_ws_hello(
    text: &str,
    remote: &dyn RemoteInputApi,
    connection: SessionId,
    peer: IpAddr,
    cookie: Option<SecretValue>,
) -> Result<(RemoteAuthResult, bool), BackendError> {
    let Ok(hello) = serde_json::from_str::<Hello>(text) else {
        return Ok((RemoteAuthResult::BadPin, false));
    };
    if hello.kind != "hello"
        || (!hello.pin.is_empty() && !openless_core::validate_pairing_pin(&hello.pin))
    {
        return Ok((RemoteAuthResult::BadPin, false));
    }
    let result = remote
        .authenticate(
            connection,
            peer.to_string(),
            SecretValue::new(hello.pin),
            cookie,
        )
        .await?;
    Ok((result, hello.partials))
}

fn pairing_error(reason: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        format!("remote browser pairings: {reason}"),
    )
}

pub async fn load_pairings(dir: PathBuf) -> Result<Vec<PairedBrowser>, BackendError> {
    tokio::task::spawn_blocking(move || read_trusted_devices(&dir.join(TRUSTED_DEVICES_FILE)))
        .await
        .map_err(pairing_error)?
        .map_err(pairing_error)
}

pub async fn save_pairings(dir: PathBuf, devices: Vec<PairedBrowser>) -> Result<(), BackendError> {
    tokio::task::spawn_blocking(move || {
        persist_trusted_devices(&dir.join(TRUSTED_DEVICES_FILE), &devices)
    })
    .await
    .map_err(pairing_error)?
    .map_err(pairing_error)
}
fn validate_regular_file(path: &Path) -> Result<Option<std::fs::Metadata>, String> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot inspect trusted device store: {error}")),
    };
    if !metadata.file_type().is_file() || metadata.len() > MAX_TRUSTED_DEVICES_BYTES {
        return Err("trusted device store must be a regular file under 16 KiB".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err("trusted device store must be a single-link regular file".into());
        }
    }
    Ok(Some(metadata))
}

fn read_trusted_devices(path: &Path) -> Result<Vec<PairedBrowser>, String> {
    if validate_regular_file(path)?.is_none() {
        return Ok(Vec::new());
    }
    let file = std::fs::File::open(path)
        .map_err(|error| format!("cannot open trusted device store: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata = file
            .metadata()
            .map_err(|error| format!("cannot inspect open trusted device store: {error}"))?;
        if !metadata.file_type().is_file()
            || metadata.nlink() != 1
            || metadata.len() > MAX_TRUSTED_DEVICES_BYTES
        {
            return Err("trusted device store failed validation after open".into());
        }
        if metadata.permissions().mode() & 0o777 != 0o600 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|error| format!("cannot protect trusted device store: {error}"))?;
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_TRUSTED_DEVICES_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read trusted device store: {error}"))?;
    if bytes.len() as u64 > MAX_TRUSTED_DEVICES_BYTES {
        return Err("trusted device store exceeds 16 KiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "trusted device store is damaged".to_string())
}

fn persist_trusted_devices(path: &Path, devices: &[PairedBrowser]) -> Result<(), String> {
    let directory = path
        .parent()
        .ok_or("trusted device store directory is unavailable")?;
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("cannot create trusted device directory: {error}"))?;
    let _ = validate_regular_file(path)?;
    let bytes = serde_json::to_vec(devices).map_err(|error| error.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)
        .map_err(|error| format!("cannot create trusted device temp file: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("cannot protect trusted device temp file: {error}"))?;
    }
    temp.write_all(&bytes)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|error| format!("cannot write trusted device store: {error}"))?;
    temp.persist(path)
        .map_err(|error| format!("cannot persist trusted device store: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_and_cookie_are_checked_before_recognition() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "192.168.1.5".parse().unwrap());
        let response = page_headers(&headers);
        let cookie = response[header::SET_COOKIE].to_str().unwrap();
        assert!(cookie.contains("HttpOnly; Secure; SameSite=Strict"));
        headers.insert(
            header::COOKIE,
            cookie.split(';').next().unwrap().parse().unwrap(),
        );
        assert!(websocket_cookie(&headers).unwrap().0.is_none());
        headers.insert(header::ORIGIN, "https://192.168.1.5:443".parse().unwrap());
        let (token, set_cookie) = websocket_cookie(&headers).unwrap();
        assert_eq!(token.unwrap().expose_secret().len(), 64);
        assert!(set_cookie.is_none());
        for origin in [
            "null",
            "http://192.168.1.5",
            "https://192.168.1.5:8443",
            "https://other.example",
        ] {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
            assert!(websocket_cookie(&headers).is_err());
        }
    }

    #[tokio::test]
    async fn device_trust_round_trips_and_revocation_is_durable() {
        let dir = tempfile::tempdir().unwrap();
        let root = || dir.path().to_owned();
        save_pairings(
            root(),
            vec![PairedBrowser {
                digest: [5; 32],
                expires_at: 365,
            }],
        )
        .await
        .unwrap();
        assert_eq!(load_pairings(root()).await.unwrap()[0].digest, [5; 32]);
        save_pairings(root(), vec![]).await.unwrap();
        assert!(load_pairings(root()).await.unwrap().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            let file = dir.path().join(TRUSTED_DEVICES_FILE);
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
            let link = dir.path().join("link");
            symlink(file, &link).unwrap();
            assert!(read_trusted_devices(&link).is_err());
            assert!(persist_trusted_devices(&link, &[]).is_err());
        }
    }
}
