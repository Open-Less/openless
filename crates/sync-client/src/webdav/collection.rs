use super::{strong, Fault, Result, Url};
use roxmltree::{Document, Node, ParsingOptions};

pub(super) fn object_name(value: &str) -> bool {
    (1..=256).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

// Compare the original spelling too. URL parsing can normalize numeric aliases into localhost.
#[cfg(any(test, feature = "test-loopback"))]
pub(crate) fn loopback_origin(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("http://") else {
        return false;
    };
    ["127.0.0.1", "[::1]"].iter().any(|host| {
        authority == *host
            || authority
                .strip_prefix(host)
                .and_then(|s| s.strip_prefix(':'))
                .is_some_and(|port| {
                    port.bytes().all(|b| b.is_ascii_digit())
                        && port.parse::<u16>().is_ok_and(|n| n != 0)
                })
    })
}

// Validate raw segments before URL parsing can normalize dot segments. Decode once
// for comparison only. Keep the original escaped bytes in the outgoing request.
fn path_segments(path: &str) -> Result<Vec<String>> {
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let relative = path.strip_prefix('/').ok_or(Fault::Format)?;
    relative
        .split('/')
        .map(|segment| {
            if matches!(segment, "" | "." | "..") || segment.contains(['?', '#', '\\']) {
                return Err(Fault::Format);
            }
            let mut parts = segment.split('%');
            let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
            for part in parts {
                let digits = part
                    .get(..2)
                    .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or(Fault::Format)?;
                let byte = u8::from_str_radix(digits, 16).map_err(|_| Fault::Format)?;
                if matches!(byte, b'/' | b'\\' | b'.' | b'%') {
                    return Err(Fault::Format);
                }
                bytes.push(byte);
                bytes.extend_from_slice(&part.as_bytes()[2..]);
            }
            let decoded = String::from_utf8(bytes).map_err(|_| Fault::Format)?;
            if decoded.chars().any(char::is_control) {
                return Err(Fault::Format);
            }
            Ok(decoded)
        })
        .collect()
}

pub(super) fn endpoint(base: &str, vault: &str) -> Result<Url> {
    // Validate the spelling before URL parsing can silently normalize dot segments.
    if !object_name(vault)
        || base.len() > 8192
        || base.contains(['@', '?', '#', '\\'])
        || base.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Fault::Format);
    }
    let (_, rest) = base.split_once("://").ok_or(Fault::Format)?;
    let end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.is_empty() || authority.contains('%') {
        return Err(Fault::Format);
    }
    path_segments(path)?;
    let url = Url::parse(&format!("{}/{vault}/", base.trim_end_matches('/')))
        .map_err(|_| Fault::Format)?;
    #[cfg(any(test, feature = "test-loopback"))]
    let allow_local = base.strip_prefix("http://").is_some_and(|rest| {
        let authority = rest.split('/').next().unwrap_or_default();
        loopback_origin(&format!("http://{authority}"))
    });
    #[cfg(not(any(test, feature = "test-loopback")))]
    let allow_local = false;
    if !url.has_host()
        || !(allow_local || url.scheme() == "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Fault::Format);
    }
    Ok(url)
}

fn one<'a, 'input>(parent: Node<'a, 'input>, name: &str) -> Result<Node<'a, 'input>> {
    let mut children = parent.children().filter(|n| n.has_tag_name(("DAV:", name)));
    let found = children.next().ok_or(Fault::Format)?;
    if children.next().is_some() {
        return Err(Fault::Format);
    }
    Ok(found)
}

fn simple_text<'a, 'input>(node: Node<'a, 'input>) -> Result<&'a str> {
    if node.children().count() != 1 {
        return Err(Fault::Format);
    }
    node.text().ok_or(Fault::Format)
}

pub(super) fn check(bytes: &[u8], url: &Url) -> Result<()> {
    let xml = std::str::from_utf8(bytes).map_err(|_| Fault::Format)?;
    if xml.contains("<!DOCTYPE") {
        return Err(Fault::Format);
    }
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 4096,
            ..Default::default()
        },
    )
    .map_err(|_| Fault::Format)?;
    let root = doc.root_element();
    if !root.has_tag_name(("DAV:", "multistatus")) {
        return Err(Fault::Format);
    }
    let response = one(root, "response")?;
    let href = simple_text(one(response, "href")?)?;
    let origin = url.as_str().strip_suffix(url.path()).ok_or(Fault::Format)?;
    let path = href.strip_prefix(origin).unwrap_or(href);
    if path_segments(path)? != path_segments(url.path())? {
        return Err(Fault::Format);
    }
    let mut collection = false;
    let mut etag = false;
    for stat in response
        .children()
        .filter(|n| n.has_tag_name(("DAV:", "propstat")))
    {
        let mut status = simple_text(one(stat, "status")?)?.split_ascii_whitespace();
        if !matches!(
            status.next(),
            Some("HTTP/1.0" | "HTTP/1.1" | "HTTP/2" | "HTTP/2.0")
        ) {
            return Err(Fault::Format);
        }
        let code = status
            .next()
            .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
            .ok_or(Fault::Format)?;
        let prop = one(stat, "prop")?;
        if code != "200" {
            continue;
        }
        for item in prop.children().filter(Node::is_element) {
            if item.has_tag_name(("DAV:", "resourcetype")) {
                if collection {
                    return Err(Fault::Format);
                }
                one(item, "collection")?;
                collection = true;
            } else if item.has_tag_name(("DAV:", "getetag")) {
                if etag || !strong(simple_text(item)?) {
                    return Err(Fault::Weak);
                }
                etag = true;
            }
        }
    }
    if !collection {
        return Err(Fault::Format);
    }
    Ok(())
}
