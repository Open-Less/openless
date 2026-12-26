use super::*;
use hmac::{Hmac, KeyInit, Mac};
use zeroize::Zeroizing;

pub(super) fn target(cfg: &Config, mut url: Url) -> Result<Url, StoreError> {
    if cfg.username.is_empty()
        || !cfg
            .username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        || !cfg
            .region
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || !cfg.session_token.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(Invalid);
    }
    let mut path = String::new();
    let mut input = url.path().bytes();
    while let Some(mut b) = input.next() {
        if b == b'/' {
            path.push('/');
            continue;
        }
        if b == b'%' {
            let pair = [input.next().ok_or(Invalid)?, input.next().ok_or(Invalid)?];
            hex::decode_to_slice(pair, std::slice::from_mut(&mut b)).map_err(|_| Invalid)?;
            if b == b'/' {
                return Err(Invalid);
            }
        }
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            path.push(b as char);
        } else {
            use std::fmt::Write;
            write!(path, "%{b:02X}").map_err(|_| Invalid)?;
        }
    }
    url.set_path(&path);
    Ok(url)
}

fn mac(key: &[u8], data: &str) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let mut h = Hmac::<Sha256>::new_from_slice(key).map_err(|_| Invalid)?;
    h.update(data.as_bytes());
    Ok(Zeroizing::new(h.finalize().into_bytes().to_vec()))
}

pub(super) fn sign(
    cfg: &Config,
    url: &Url,
    mut req: RequestBuilder,
    body: Option<&[u8]>,
    version: Option<&str>,
) -> Result<RequestBuilder, StoreError> {
    let time = jiff::Timestamp::now()
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string();
    let date = &time[..8];
    let region = if cfg.region.is_empty() {
        "us-east-1"
    } else {
        &cfg.region
    };
    let method = if body.is_some() { "PUT" } else { "GET" };
    let hash = hex::encode(Sha256::digest(body.unwrap_or_default()));
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    let mut names = String::from("host");
    let mut headers = Zeroizing::new(format!("host:{host}\n"));
    let condition = match (body.is_some(), version) {
        (true, Some(v)) => Some(("if-match", v)),
        (true, None) => Some(("if-none-match", "*")),
        (false, Some(v)) => Some(("if-none-match", v)),
        _ => None,
    };
    if let Some((name, value)) = condition {
        names.push(';');
        names.push_str(name);
        headers.push_str(&format!("{name}:{value}\n"));
    }
    names.push_str(";x-amz-content-sha256;x-amz-date");
    headers.push_str(&format!("x-amz-content-sha256:{hash}\nx-amz-date:{time}\n"));
    if !cfg.session_token.is_empty() {
        names.push_str(";x-amz-security-token");
        headers.push_str("x-amz-security-token:");
        headers.push_str(&cfg.session_token);
        headers.push('\n');
        req = req.header("x-amz-security-token", sensitive(&cfg.session_token)?);
    }
    let canonical = Zeroizing::new(format!(
        "{method}\n{}\n\n{}\n{names}\n{hash}",
        url.path(),
        headers.as_str()
    ));
    let scope = format!("{date}/{region}/s3/aws4_request");
    let message = format!(
        "AWS4-HMAC-SHA256\n{time}\n{scope}\n{}",
        hex::encode(Sha256::digest(canonical.as_bytes()))
    );
    let seed = Zeroizing::new(format!("AWS4{}", cfg.secret));
    let day = mac(seed.as_bytes(), date)?;
    let regional = mac(&day, region)?;
    let service = mac(&regional, "s3")?;
    let signing = mac(&service, "aws4_request")?;
    let signature = hex::encode(mac(&signing, &message)?.as_slice());
    let auth = Zeroizing::new(format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={signature}",
        cfg.username
    ));
    Ok(req
        .header("x-amz-content-sha256", hash)
        .header("x-amz-date", time)
        .header(header::AUTHORIZATION, sensitive(&auth)?))
}

fn sensitive(value: &str) -> Result<header::HeaderValue, StoreError> {
    let mut header = header::HeaderValue::from_str(value).map_err(|_| Invalid)?;
    header.set_sensitive(true);
    Ok(header)
}
