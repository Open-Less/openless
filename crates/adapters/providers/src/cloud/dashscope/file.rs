//! Submit a single private temporary object and fetch only the matching task.
//! The model bearer is confined to the configured DashScope origin.
use super::*;
use reqwest::multipart::{Form, Part};
use url::Url;

fn transfer_url(origin: &Url, raw: &str) -> Result<Url, ProviderError> {
    let target = Url::parse(raw).map_err(|_| InvalidResponse)?;
    if !target.username().is_empty() || target.password().is_some() || target.fragment().is_some() {
        return Err(InvalidResponse);
    }
    if target.origin() == origin.origin()
        || (target.scheme() == "https"
            && origin
                .host_str()
                .is_some_and(|host| host.ends_with(".aliyuncs.com"))
            && target
                .host_str()
                .is_some_and(|host| host.ends_with(".aliyuncs.com") && host.contains(".oss-")))
    {
        Ok(target)
    } else {
        Err(InvalidResponse)
    }
}

fn field<'a>(v: &'a Value, name: &str) -> Result<&'a str, ProviderError> {
    v[name]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(InvalidResponse)
}

async fn json_response(req: RequestBuilder) -> Result<Value, ProviderError> {
    let bytes = body(req.send().await.map_err(network)?).await?;
    serde_json::from_slice(&bytes).map_err(|_| InvalidResponse)
}
impl Session {
    async fn upload_recording(&self, origin: &Url, data: Vec<u8>) -> Result<String, ProviderError> {
        let upload = origin
            .join("/api/v1/uploads")
            .map_err(|_| InvalidConfiguration)?;
        let request = self
            .client
            .get(upload)
            .query(&[("action", "getPolicy"), ("model", self.model()?)]);
        let policy = json_response(self.authorize(request)).await?;
        let policy = &policy["data"];
        let host = transfer_url(origin, field(policy, "upload_host")?)?;
        let dir = field(policy, "upload_dir")?;
        if dir
            .split('/')
            .any(|s| s.is_empty() || matches!(s, "." | ".."))
            || field(policy, "x_oss_object_acl")? != "private"
        {
            return Err(InvalidResponse);
        }
        let filename = format!("{}.wav", Uuid::new_v4().simple());
        let key = format!("{dir}/{filename}");
        let mut form = Form::new();
        for (key, source) in [
            ("OSSAccessKeyId", "oss_access_key_id"),
            ("Signature", "signature"),
            ("policy", "policy"),
            ("x-oss-object-acl", "x_oss_object_acl"),
            ("x-oss-forbid-overwrite", "x_oss_forbid_overwrite"),
        ] {
            form = form.text(key, field(policy, source)?.to_owned());
        }
        let form = form
            .text("key", key.clone())
            .text("success_action_status", "200")
            .part(
                "file",
                Part::bytes(data)
                    .file_name(filename)
                    .mime_str("audio/wav")
                    .map_err(network)?,
            );
        let response = self
            .client
            .post(host)
            .multipart(form)
            .send()
            .await
            .map_err(network)?;
        if !response.status().is_success() {
            return Err(ServiceUnavailable);
        }
        Ok(format!("oss://{key}"))
    }
    pub(in crate::cloud) async fn file_transcription(
        &self,
        wav: Vec<u8>,
        purpose: speech::Purpose,
    ) -> Result<String, ProviderError> {
        let base = Url::parse(&self.target.endpoint).map_err(|_| InvalidConfiguration)?;
        let url = self.upload_recording(&base, wav).await?;
        let mut body = json!({"model":self.model()?,"input":{"file_urls":[url]},"parameters":{"channel_id":[0]}});
        if let Some(v) = &self.options.vocabulary_id {
            body["parameters"]["vocabulary_id"] = v.clone().into();
        }
        let created = json_response(
            self.json(self.target.endpoint.clone(), body)
                .header("X-DashScope-Async", "enable")
                .header("X-DashScope-OssResourceResolve", "enable"),
        )
        .await?;
        let id = field(&created["output"], "task_id")?;
        if id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(InvalidResponse);
        }
        let task = base
            .join(&format!("/api/v1/tasks/{id}"))
            .map_err(|_| InvalidResponse)?;
        timeout(Duration::from_secs(300), async {
            loop {
                let response = json_response(self.authorize(self.client.get(task.clone()))).await?;
                let output = &response["output"];
                if output["task_id"] != id {
                    return Err(InvalidResponse);
                }
                match field(output, "task_status")? {
                    "PENDING" | "RUNNING" => tokio::time::sleep(Duration::from_secs(1)).await,
                    "SUCCEEDED" => {
                        let result = &output["results"][0];
                        if result["subtask_status"] != "SUCCEEDED" {
                            return Err(InvalidResponse);
                        }
                        let url = transfer_url(&base, field(result, "transcription_url")?)?;
                        let report = json_response(self.client.get(url)).await?;
                        let transcripts =
                            report["transcripts"].as_array().ok_or(InvalidResponse)?;
                        if purpose == speech::Purpose::Probe
                            && (transcripts.is_empty() || transcripts[0]["text"] == "")
                        {
                            return Ok(String::new());
                        }
                        return Ok(
                            field(transcripts.first().ok_or(InvalidResponse)?, "text")?.to_owned()
                        );
                    }
                    _ => return Err(ServiceUnavailable),
                }
            }
        })
        .await
        .map_err(|_| Timeout)?
    }
}
