//! Exercise the OS server directly. No proxy, service shim or external credentials.
use super::*;
use std::{
    fs,
    process::{Child, Command, Stdio},
};
use tokio::net::{TcpListener, TcpStream};

struct Apache(Child);
impl Drop for Apache {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn probe_system_apache(etag_config: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let files = root.join("files");
    fs::create_dir(&files).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let config = root.join("httpd.conf");
    // Synthetic fixture password, never a user credential.
    fs::write(
        root.join("users"),
        "fixture:$2y$04$rbHFdZEEeFm14hunEYRD7efKBn3yXzD8efXWZHo0LpnVLMyDKFTt.\n",
    )
    .unwrap();
    fs::write(
        &config,
        format!(
            r#"ServerRoot "."
DefaultRuntimeDir "."
ServerName 127.0.0.1
Listen {addr}
LoadModule mpm_prefork_module /usr/libexec/apache2/mod_mpm_prefork.so
LoadModule unixd_module /usr/libexec/apache2/mod_unixd.so
LoadModule authn_core_module /usr/libexec/apache2/mod_authn_core.so
LoadModule authz_core_module /usr/libexec/apache2/mod_authz_core.so
LoadModule authz_user_module /usr/libexec/apache2/mod_authz_user.so
LoadModule auth_basic_module /usr/libexec/apache2/mod_auth_basic.so
LoadModule authn_file_module /usr/libexec/apache2/mod_authn_file.so
LoadModule dav_module /usr/libexec/apache2/mod_dav.so
LoadModule dav_fs_module /usr/libexec/apache2/mod_dav_fs.so
DocumentRoot "files"
PidFile "server.pid"
ErrorLog "error.log"
DavLockDB "davlock"
KeepAlive Off
{etag_config}
<Directory "{}">
  Options None
  Dav On
  AuthType Basic
  AuthName "Fixture"
  AuthUserFile "users"
  Require valid-user
</Directory>
"#,
            files.display()
        ),
    )
    .unwrap();
    drop(listener);
    let mut server = Apache(
        Command::new("/usr/sbin/httpd")
            .current_dir(&root)
            .env("TMPDIR", &root)
            .arg("-X")
            .arg("-d")
            .arg(&root)
            .arg("-f")
            .arg(config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            assert!(
                server.0.try_wait().unwrap().is_none(),
                "Apache exited during startup"
            );
            if TcpStream::connect(addr).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let dir = HttpWebDavDirectory::basic(
        &format!("http://{addr}"),
        "vault",
        "fixture",
        "sample-password-only",
    )
    .unwrap();
    dir.probe_capabilities().await.unwrap();
    assert!(fs::read_dir(files.join("vault")).unwrap().next().is_none());
}

#[tokio::test]
async fn stock_mod_dav_fs_default_etag() {
    probe_system_apache("").await;
}

#[tokio::test]
async fn stock_mod_dav_fs_digest_etag() {
    probe_system_apache("FileETag Digest").await;
}
