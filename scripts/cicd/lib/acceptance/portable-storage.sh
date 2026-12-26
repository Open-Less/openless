#!/usr/bin/env bash
# Exercise released service implementations with one-use accounts on a disposable runner.
set -euo pipefail
[[ "${RUNNER_ENVIRONMENT:-}" == github-hosted && "${RUNNER_OS:-}" == Linux ]] || exit 2
umask 077
root=$(mktemp -d)
dav_pid=
s3_name="openless-s3-${GITHUB_RUN_ID}-$$"
azure_name="openless-blob-${GITHUB_RUN_ID}-$$"
cleanup() {
  if [[ -n "$dav_pid" ]]; then kill "$dav_pid" 2>/dev/null || true; fi
  docker rm -f "$azure_name" "$s3_name" >/dev/null 2>&1 || true
  rm -rf -- "$root"
}
trap cleanup EXIT

export MINIO_ROOT_USER="test$(openssl rand -hex 8)"
export MINIO_ROOT_PASSWORD="$(openssl rand -hex 24)"
export OL_DAV_PASSWORD="$(openssl rand -hex 20)"
azure_key=$(openssl rand -base64 48)
export AZURITE_ACCOUNTS="olsync:$azure_key"
export AZURE_CONFIG_DIR="$root/azure-cli" AZURE_CORE_COLLECT_TELEMETRY=false
export AWS_EC2_METADATA_DISABLED=true AWS_MAX_ATTEMPTS=2
# The upstream Quay repository no longer permits anonymous pulls. Pin the
# published community build by manifest digest on this disposable runner.
s3_image=docker.io/pgsty/minio:RELEASE.2026-08-04T00-00-00Z@sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372
blob_image=mcr.microsoft.com/azure-storage/azurite:3.35.0
docker run --rm -d --name "$s3_name" -p 127.0.0.1::9000 -e MINIO_ROOT_USER -e MINIO_ROOT_PASSWORD \
  "$s3_image" server /data >"$root/s3.id" &
s3_boot=$!
docker run --rm -d --name "$azure_name" -p 127.0.0.1::10000 -e AZURITE_ACCOUNTS \
  "$blob_image" azurite-blob --blobHost 0.0.0.0 --silent --skipApiVersionCheck >"$root/azure.id" &
blob_boot=$!

if ! command -v apache2 >/dev/null || ! command -v htpasswd >/dev/null; then
  sudo apt-get -o Acquire::Retries=3 update -qq
  sudo apt-get -o Acquire::Retries=3 install --no-install-recommends -y apache2-bin apache2-utils
fi
dav_port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
mkdir "$root/data"
printf '%s\n' "$OL_DAV_PASSWORD" | htpasswd -ci "$root/users" tester >/dev/null
cat >"$root/httpd.conf" <<CONF
ServerRoot "$root"
ServerName 127.0.0.1
Listen 127.0.0.1:$dav_port
PidFile "$root/httpd.pid"
ErrorLog "$root/httpd.log"
DefaultRuntimeDir "$root"
LoadModule mpm_event_module /usr/lib/apache2/modules/mod_mpm_event.so
LoadModule authn_core_module /usr/lib/apache2/modules/mod_authn_core.so
LoadModule authn_file_module /usr/lib/apache2/modules/mod_authn_file.so
LoadModule authz_core_module /usr/lib/apache2/modules/mod_authz_core.so
LoadModule authz_user_module /usr/lib/apache2/modules/mod_authz_user.so
LoadModule auth_basic_module /usr/lib/apache2/modules/mod_auth_basic.so
LoadModule dav_module /usr/lib/apache2/modules/mod_dav.so
LoadModule dav_fs_module /usr/lib/apache2/modules/mod_dav_fs.so
DavLockDB "$root/locks"
DocumentRoot "$root/data"
<Directory "$root/data">
  Dav On
  FileETag MTime Size Inode
  AuthType Basic
  AuthName "Isolated test"
  AuthUserFile "$root/users"
  Require valid-user
</Directory>
CONF
apache2 -f "$root/httpd.conf" -DFOREGROUND &
dav_pid=$!
wait "$s3_boot"
wait "$blob_boot"
s3=$(docker port "$s3_name" 9000/tcp)
azure=$(docker port "$azure_name" 10000/tcp)
curl -fsS --retry 12 --retry-connrefused --retry-delay 1 --max-time 5 "http://$s3/minio/health/ready" >/dev/null
AWS_ACCESS_KEY_ID="$MINIO_ROOT_USER" AWS_SECRET_ACCESS_KEY="$MINIO_ROOT_PASSWORD" \
  aws --endpoint-url "http://$s3" --region us-east-1 s3api create-bucket --bucket encrypted >/dev/null
export AZURE_STORAGE_CONNECTION_STRING="DefaultEndpointsProtocol=http;AccountName=olsync;AccountKey=$azure_key;BlobEndpoint=http://$azure/olsync;"
az storage container create --name encrypted --only-show-errors -o none
signature=$(az storage blob generate-sas --container-name encrypted --name voice.bin \
  --permissions rcw --expiry "$(date -u -d '+1 hour' +%Y-%m-%dT%H:%MZ)" --only-show-errors -o tsv)
[[ -n "$signature" ]]
export OL_AZURE_SIGNATURE="$signature"
export OL_S3_HOST="https://$s3/encrypted/voice.bin"
export OL_AZURE_HOST="https://$azure/olsync/encrypted/voice.bin"
export OL_DAV_HOST="https://127.0.0.1:$dav_port/voice.bin"
unset AZURE_STORAGE_CONNECTION_STRING AZURITE_ACCOUNTS azure_key signature
kill -0 "$dav_pid"
cargo test --locked -p openless-core -p openless-ask-host --lib \
  cloud_sync_e2ee::tests::external::independent_storage_interoperability:: -- --ignored --test-threads=3 --nocapture \
  | tee "$root/results"
for backend in WebDav S3 Azure; do
  grep -q "PASS portable $backend:" "$root/results"
done
