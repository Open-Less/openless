//! Keep unverified prefixes outside published model generations. Each retry
//! binds the prefix to the catalog digest, even when a different mirror is used.
use super::{Download, Downloads, package::storage};
use crate::stream::produce;
use openless_providers_contract::{
    LocalModelError::{self, *},
    LocalModelEvent,
};
use openless_values::{BoxFuture, BoxStream};
use reqwest::{
    StatusCode,
    header::{CONTENT_RANGE, RANGE},
};
use sha2::{Digest, Sha256};
use std::{
    future::poll_fn,
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc::Sender,
};

pub struct HttpsDownloads(reqwest::Client);
impl HttpsDownloads {
    pub fn new() -> Result<Self, LocalModelError> {
        reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map(Self)
            .map_err(|_| SourceUnavailable)
    }
}

async fn request(
    client: reqwest::Client,
    url: String,
    offset: u64,
) -> Result<Download, LocalModelError> {
    let mut req = client.get(&url);
    if offset != 0 {
        req = req.header(RANGE, format!("bytes={offset}-"));
    }
    let mut res = req.send().await.map_err(|_| SourceUnavailable)?;
    if offset != 0 && res.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        res = client
            .get(url)
            .send()
            .await
            .map_err(|_| SourceUnavailable)?;
    }
    let start = match res.status() {
        StatusCode::OK => 0,
        StatusCode::PARTIAL_CONTENT if offset != 0 => {
            let range = res
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.strip_prefix("bytes "))
                .and_then(|s| s.split_once('/'))
                .ok_or(SourceUnavailable)?;
            let (start, end) = range.0.split_once('-').ok_or(SourceUnavailable)?;
            let end = end.parse::<u64>().map_err(|_| SourceUnavailable)?;
            if start.parse() != Ok(offset)
                || end < offset
                || end == u64::MAX
                || range.1.parse() != Ok(end + 1)
                || res
                    .content_length()
                    .is_some_and(|len| len != end + 1 - offset)
            {
                return Err(SourceUnavailable);
            }
            offset
        }
        _ => return Err(SourceUnavailable),
    };
    Ok(Download {
        offset: start,
        chunks: produce(move |output| async move {
            while let Some(chunk) = res.chunk().await.map_err(|_| SourceUnavailable)? {
                output.send(chunk.to_vec()).await.map_err(|_| Cancelled)?;
            }
            Ok(())
        }),
    })
}

impl Downloads for HttpsDownloads {
    fn fetch(&self, url: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
        let client = self.0.clone();
        produce(move |output| async move {
            let mut input = request(client, url, 0).await?.chunks;
            while let Some(chunk) = poll_fn(|cx| input.as_mut().poll_next(cx)).await {
                output.send(chunk?).await.map_err(|_| Cancelled)?;
            }
            Ok(())
        })
    }

    fn fetch_from(
        &self,
        url: String,
        offset: u64,
    ) -> BoxFuture<'_, Result<Download, LocalModelError>> {
        Box::pin(request(self.0.clone(), url, offset))
    }
}

pub(super) struct Transfer<'a> {
    pub root: &'a Path,
    pub source: &'a dyn Downloads,
    pub events: &'a Sender<LocalModelEvent>,
    pub total: Option<u64>,
}

impl Transfer<'_> {
    pub async fn file(
        &self,
        url: String,
        expected: [u8; 32],
        size: Option<u64>,
        before: u64,
        mut combined: Option<&mut Sha256>,
    ) -> Result<PathBuf, LocalModelError> {
        let key = Sha256::digest(expected);
        let path = self.root.join(format!(".openless-{key:x}.part"));
        let limit = size.unwrap_or(super::package::MAX_ARCHIVE);
        let saved = match fs::symlink_metadata(&path).await {
            Ok(meta) if meta.is_file() && meta.len() <= limit => meta.len(),
            Ok(_) => return Err(IntegrityFailure),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(storage(e)),
        };

        let mut input = if Some(saved) == size {
            None
        } else {
            Some(self.source.fetch_from(url, saved).await?)
        };
        let mut received = input.as_ref().map_or(saved, |data| data.offset);
        if received != 0 && received != saved {
            return Err(SourceUnavailable);
        }

        // Never write through a previously saved file (it might be a hard link).
        // Copy and hash its bounded prefix, then atomically replace the old entry.
        let fresh = NamedTempFile::new_in(self.root).map_err(storage)?;
        let mut file = fs::File::from_std(fresh.reopen().map_err(storage)?);
        let mut hash = Sha256::new();
        let mut update = |data: &[u8]| {
            hash.update(data);
            if let Some(group) = &mut combined {
                group.update(data);
            }
        };
        if received > 0 {
            let mut previous = fs::File::open(&path).await.map_err(storage)?.take(received);
            let mut buf = vec![0u8; 128 * 1024];
            while previous.limit() > 0 {
                let count = previous.read(&mut buf).await.map_err(storage)?;
                if count == 0 {
                    return Err(IntegrityFailure);
                }
                update(&buf[..count]);
                file.write_all(&buf[..count]).await.map_err(storage)?;
            }
            file.flush().await.map_err(storage)?;
        }
        fresh.persist(&path).map_err(|e| storage(e.error))?;
        if let Some(download) = &mut input {
            while let Some(chunk) = poll_fn(|cx| download.chunks.as_mut().poll_next(cx)).await {
                let chunk = match chunk {
                    Ok(chunk) => chunk,
                    Err(error) => {
                        file.flush().await.map_err(storage)?;
                        return Err(error);
                    }
                };
                if chunk.is_empty() {
                    continue;
                }
                received += chunk.len() as u64;
                if received > limit {
                    let _ = fs::remove_file(&path).await;
                    return Err(IntegrityFailure);
                }
                file.write_all(&chunk).await.map_err(storage)?;
                update(&chunk);
                self.events
                    .send(LocalModelEvent::Downloading {
                        received_bytes: before + received,
                        total_bytes: self.total,
                    })
                    .await
                    .map_err(|_| Cancelled)?;
            }
        }
        file.flush().await.map_err(storage)?;
        if size.is_some_and(|n| n != received) {
            return Err(IntegrityFailure);
        }
        if <[u8; 32]>::from(hash.finalize()) != expected {
            let _ = fs::remove_file(&path).await;
            return Err(IntegrityFailure);
        }
        file.sync_all().await.map_err(storage)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[tokio::test]
    async fn range_requests_accept_exact_suffixes_or_full_restarts_and_reject_wrong_offsets() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for (headers, body) in [
                ("206 Partial Content\r\nContent-Range: bytes 3-5/6", "def"),
                ("200 OK", "abcdef"),
                ("206 Partial Content\r\nContent-Range: bytes 2-5/6", "cdef"),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let request: Vec<_> = BufReader::new(&socket)
                    .lines()
                    .map(Result::unwrap)
                    .take_while(|l| !l.is_empty())
                    .collect();
                assert!(
                    request
                        .iter()
                        .any(|h| h.eq_ignore_ascii_case("Range: bytes=3-"))
                );
                write!(
                    socket,
                    "HTTP/1.1 {headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let source = HttpsDownloads(reqwest::Client::builder().no_proxy().build().unwrap());
        for (start, expected) in [(3, "def"), (0, "abcdef")] {
            let mut response = source.fetch_from(url.clone(), 3).await.unwrap();
            assert_eq!(response.offset, start);
            let mut body: Vec<u8> = vec![];
            while let Some(chunk) = poll_fn(|cx| response.chunks.as_mut().poll_next(cx)).await {
                body.extend(chunk.unwrap());
            }
            assert_eq!(body, expected.as_bytes());
        }
        assert_eq!(
            source.fetch_from(url, 3).await.err(),
            Some(SourceUnavailable)
        );
        server.join().unwrap();
    }
}
