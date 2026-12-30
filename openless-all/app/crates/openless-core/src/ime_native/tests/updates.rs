use super::{fixture, session, FULL};
use crate::ime_native::{
    updates::{Domains, Hotwords},
    Kind, NativeImeEngine,
};
use std::{fs, path::PathBuf, sync::Mutex};
struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn engine() -> NativeImeEngine {
    NativeImeEngine::new(FULL, vec![fixture(Kind::Pinyin, &[("ni", "你", 200)])]).unwrap()
}
fn choices(e: &mut NativeImeEngine) -> Vec<String> {
    e.query(&mut session("ni"), &[], &|_, _| 0)
        .unwrap()
        .1
        .choices()
        .iter()
        .map(|c| c.text.to_string())
        .collect()
}
#[test]
fn domain_lifecycle() {
    let root = Root::new();
    let mut e = engine();
    let mut d = Domains::open(&root.0, &mut e).unwrap();
    let path = root.0.join("medical.dict.yaml");
    fs::write(
        &path,
        "\u{feff}# Rime\n---\nname: medical\n...\n拟\tNI\t500\n拟\tni\t1",
    )
    .unwrap();
    let id = d.import(&path, None).unwrap();
    assert_eq!(d.list().next().unwrap().count, 1);
    assert!(!choices(&mut e).contains(&"拟".into()));
    d.set_enabled(id, true, &mut e).unwrap();
    assert_eq!(choices(&mut e)[0], "拟");
    let mut e = engine();
    let mut d = Domains::open(&root.0, &mut e).unwrap();
    assert_eq!(choices(&mut e)[0], "拟");
    d.set_enabled(id, false, &mut e).unwrap();
    assert_eq!(choices(&mut e)[0], "你");
    let path = root.0.join("finance.tsv");
    fs::write(&path, "逆\tni\t400").unwrap();
    let other = d.import(&path, None).unwrap();
    d.set_enabled(other, true, &mut e).unwrap();
    d.set_enabled(id, true, &mut e).unwrap();
    d.delete(id, &mut e).unwrap();
    assert_eq!(choices(&mut e)[0], "逆");
    assert!(d.delete(id, &mut e).is_err());
    d.delete(other, &mut e).unwrap();
    assert_eq!(choices(&mut e)[0], "你");
    assert_eq!(
        Domains::open(&root.0, &mut engine())
            .unwrap()
            .list()
            .count(),
        0
    );
}
#[test]
fn text_and_invalid_imports() {
    let root = Root::new();
    let mut e = engine();
    let mut d = Domains::open(&root.0, &mut e).unwrap();
    let path = root.0.join("legal.txt");
    for bad in [
        "",
        "#empty",
        "拟 ni 0",
        "拟 n1 1",
        "拟\tni\t500\n坏\t???",
        "拟",
    ] {
        fs::write(&path, bad).unwrap();
        assert!(d.import(&path, None).is_err());
    }
    assert_eq!(d.list().count(), 0);
    fs::write(&path, "拟\n逆 ni 900").unwrap();
    let readings = crate::ime_handwriting::Readings::parse("拟\tni").unwrap();
    let id = d.import(&path, Some(&readings)).unwrap();
    d.set_enabled(id, true, &mut e).unwrap();
    let words = choices(&mut e);
    assert_eq!(words[0], "逆");
    assert!(words.contains(&"拟".into()));
}
#[tokio::test]
async fn hot_refresh_cache_merge_and_failure() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let root = Root::new();
    let mut e = engine();
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/feed", server.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for body in [
            r#"[{"word":"拟","pinyin":"NI","weight":90},{"word":"拟","pinyin":"ni","weight":1}]"#,
            "逆\tni\t150",
            "拟\tni\t800\n坏\t1",
            "逆\tni\t150",
        ] {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut lines = BufReader::new(&mut stream).lines();
            while !lines.next_line().await.unwrap().unwrap().is_empty() {}
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    assert!(Hotwords::open(&root.0, &url, 0, &mut e).is_err());
    let mut hot = Hotwords::open(&root.0, &url, 3600, &mut e).unwrap();
    let mut e = Mutex::new(e);
    assert!(hot.refresh_due(&e).await.unwrap());
    assert!(!hot.refresh_due(&e).await.unwrap());
    let words = choices(e.get_mut().unwrap());
    assert_eq!(words[0], "拟");
    assert_eq!(words.iter().filter(|s| *s == "拟").count(), 1);
    let mut restored = engine();
    let cached = Hotwords::open(&root.0, &url, 3600, &mut restored).unwrap();
    assert_eq!(cached.last_success(), hot.last_success());
    assert_eq!(choices(&mut restored)[0], "拟");
    // A second source identity is independently due and cannot inherit old rows.
    let mut hot = Hotwords::open(&root.0, &format!("{url}?v=2"), 1, e.get_mut().unwrap()).unwrap();
    assert_eq!(choices(e.get_mut().unwrap())[0], "你");
    assert!(hot.refresh_due(&e).await.unwrap());
    let last = hot.last_success();
    // Let the scheduler reach the next interval and report the invalid feed.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::select! {
        _ = hot.run(&e, |error| { tx.send(error).unwrap(); }) => panic!("scheduler stopped"),
        result = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv()) => {
            assert!(result.unwrap().unwrap().to_string().contains("line 2"));
        }
    }
    assert_eq!(hot.last_success(), last);
    assert_eq!(choices(e.get_mut().unwrap())[0], "逆");
    assert!(!hot.refresh_due(&e).await.unwrap());
    task.await.unwrap();
}
