use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

pub(super) fn target(cfg: &Config) -> Result<Url, StoreError> {
    let mut parts = cfg.endpoint.split('/');
    let owner = parts.next().ok_or(Invalid)?;
    let repo = parts.next().ok_or(Invalid)?;
    let path: Vec<_> = parts.collect();
    let branch = &cfg.branch;
    if [owner, repo].iter().any(|s| {
        s.is_empty()
            || matches!(*s, "." | "..")
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    }) || path.is_empty()
        || path.iter().any(|p| matches!(*p, "" | "." | ".."))
        || branch.is_empty()
        || branch.starts_with('-')
        || branch.ends_with('.')
        || branch.contains("..")
        || branch.contains("@{")
        || branch.contains(['~', '^', ':', '?', '*', '[', '\\'])
        || branch.chars().any(|c| c.is_control() || c == ' ')
        || branch
            .split('/')
            .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
    {
        return Err(Invalid);
    }
    let mut url = Url::parse(&format!(
        "https://api.github.com/repos/{}/{}/contents",
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase()
    ))
    .map_err(|_| Invalid)?;
    url.path_segments_mut().map_err(|_| Invalid)?.extend(path);
    Ok(url)
}

fn sha(value: &str) -> Result<&str, StoreError> {
    if value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(value)
    } else {
        Err(Invalid)
    }
}

#[derive(Deserialize)]
struct Repository {
    private: bool,
    visibility: String,
}
#[derive(Deserialize)]
struct File {
    sha: String,
    #[serde(rename = "type")]
    kind: String,
    size: usize,
    encoding: String,
    content: String,
    submodule_git_url: Option<String>,
}
#[derive(Deserialize)]
struct Branch {
    commit: Commit,
}
#[derive(Deserialize)]
struct Commit {
    sha: String,
}

impl Store {
    fn repo(&self) -> Url {
        let mut url = self.target.clone();
        let path = url.path().split('/').take(4).collect::<Vec<_>>().join("/");
        url.set_path(&path);
        url
    }

    fn github(&self, req: RequestBuilder) -> RequestBuilder {
        req.bearer_auth(&self.config.secret)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header(header::CACHE_CONTROL, "no-cache")
    }

    async fn github_json<T: serde::de::DeserializeOwned>(&self, url: Url) -> Result<T, StoreError> {
        let res = get(self.github(self.client.get(url))).await?;
        if res.status().as_u16() != 200 {
            return Err(status(&res, false));
        }
        serde_json::from_slice(&bounded(res, 256 * 1024).await?).map_err(|_| Unsafe)
    }

    async fn private_repo(&self) -> Result<(), StoreError> {
        let repo: Repository = self.github_json(self.repo()).await?;
        if !repo.private || repo.visibility != "private" {
            return Err(Unsafe);
        }
        Ok(())
    }

    pub(super) async fn github_read(&self, known: Option<&str>) -> Result<Read, StoreError> {
        known.map(sha).transpose()?;
        self.private_repo().await?;
        let mut branch = self.repo();
        branch
            .path_segments_mut()
            .map_err(|_| Invalid)?
            .extend(["branches", self.config.branch.as_str()]);
        let head: Branch = self.github_json(branch).await?;
        let req = self
            .github(self.client.get(self.target.clone()))
            .query(&[("ref", sha(&head.commit.sha).map_err(|_| Unsafe)?)])
            .header(header::ACCEPT, "application/vnd.github.object+json");
        let res = get(req).await?;
        match res.status().as_u16() {
            404 => {
                #[derive(Deserialize)]
                struct ErrorBody {
                    message: String,
                }
                let error: ErrorBody =
                    serde_json::from_slice(&bounded(res, 65536).await?).map_err(|_| Unsafe)?;
                if error.message == "Not Found" {
                    return Ok(Read::Missing);
                }
                return Err(Unavailable);
            }
            200 => (),
            _ => return Err(status(&res, false)),
        }
        let file: File =
            serde_json::from_slice(&bounded(res, 2 * 1024 * 1024).await?).map_err(|_| Unsafe)?;
        if file.kind != "file" || file.submodule_git_url.is_some() || file.size == 0 {
            return Err(Unsafe);
        }
        if file.size > LIMIT {
            return Err(TooLarge);
        }
        let version = sha(&file.sha).map_err(|_| Unsafe)?.to_owned();
        if known == Some(version.as_str()) {
            return Ok(Read::Unchanged);
        }
        let bytes = match file.encoding.as_str() {
            "base64" => STANDARD
                .decode(file.content.replace(['\r', '\n'], ""))
                .map_err(|_| Unsafe)?,
            "none" => {
                let mut url = self.repo();
                url.path_segments_mut()
                    .map_err(|_| Invalid)?
                    .extend(["git", "blobs", &version]);
                let res = get(self
                    .github(self.client.get(url))
                    .header(header::ACCEPT, "application/vnd.github.raw+json"))
                .await?;
                if res.status().as_u16() != 200 {
                    return Err(status(&res, false));
                }
                bounded(res, file.size).await?
            }
            _ => return Err(Unsafe),
        };
        if bytes.len() != file.size {
            return Err(Unsafe);
        }
        Ok(Read::Found { version, bytes })
    }

    pub(super) async fn github_write(
        &self,
        expected: Option<&str>,
        bytes: &[u8],
        permit: &(dyn Fn() -> bool + Sync),
    ) -> Result<(), StoreError> {
        let mut body = serde_json::json!({"message":"Sync encrypted snapshot","branch":self.config.branch,"content":STANDARD.encode(bytes)});
        if let Some(v) = expected {
            body["sha"] = sha(v)?.into();
        }
        self.private_repo().await?;
        put(
            self.github(self.client.put(self.target.clone()))
                .json(&body),
            true,
            permit,
        )
        .await
    }
}
