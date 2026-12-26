[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "../../..")).Path
$surfaceFile = Join-Path $repoRoot "platforms/linux/host/src/lib.rs"
$source = Get-Content -Raw -LiteralPath $surfaceFile
$linuxManifest = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "platforms/linux/host/Cargo.toml")
$coreManifest = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "crates/core/Cargo.toml")
$apiRoot = Join-Path $repoRoot "crates/core/src/api"
$coreApi = @(
    Get-Content -Raw -LiteralPath "$apiRoot.rs"
    Get-ChildItem -LiteralPath $apiRoot -Filter "*.rs" -File -Recurse |
        ForEach-Object { Get-Content -Raw -LiteralPath $_.FullName }
) -join [Environment]::NewLine
$mainSource = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "apps/desktop/linux/main.rs")
$mainSource += (Get-ChildItem -LiteralPath (Join-Path $repoRoot "platforms/linux/runtime/src") -Filter "*.rs" | Sort-Object Name | ForEach-Object { Get-Content -Raw -LiteralPath $_.FullName }) -join "`n"
$backendSource = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "platforms/linux/host/src/backend.rs")
$qaSource = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "platforms/linux/host/src/qa.rs")
$selectionSource = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "platforms/linux/host/src/selection.rs")
function Read-ProductionRemoteSource([string]$path) {
    $text = Get-Content -Raw -LiteralPath (Join-Path $repoRoot $path)
    return ($text -split '(?m)^#\[cfg\(test\)\]\s*\r?\nmod tests\b', 2)[0]
}
$remoteSource = Read-ProductionRemoteSource 'platforms/linux/host/src/remote_input.rs'
$desktopRemote = Read-ProductionRemoteSource 'apps/desktop/src/remote_server/mod.rs'
$sharedTransport = Read-ProductionRemoteSource 'crates/adapters-desktop/src/remote_server/transport.rs'
$sharedBrowser = Read-ProductionRemoteSource 'crates/adapters-desktop/src/remote_server/browser.rs'

$forbidden = @(
    'pub use openless_core::domains::\*',
    'ActivityStore',
    'CorrectionRuleStore',
    'DictionaryStore',
    'HistoryStore',
    'StylePackStore',
    'HISTORY_CAP',
    'pub use openless_core::\{\s*activity',
    'style_pack_store',
    'selection_voice_intent'
)

$violations = @($forbidden | Where-Object { $source -match $_ })
if ($violations.Count -gt 0) {
    Write-Error "Linux host public surface exposes core implementation details: $($violations -join ', ')"
    exit 1
}

if ($linuxManifest -match 'legacy-preferences-write' -or $coreManifest -match 'legacy-preferences-write') {
    Write-Error "The legacy whole-document preferences feature must not exist in Core or Linux manifests"
    exit 1
}

if ($mainSource -notmatch 'claim_single_instance' -or
    $mainSource -notmatch 'hotkeys::spawn\s*\(') {
    Write-Error "Linux backend entrypoint must wire single-instance and fcitx5 hotkeys"
    exit 1
}

if ($backendSource -match 'qa_runtime:\s*None' -or
    $backendSource -notmatch 'RemoteInputService::new') {
    Write-Error "Linux production builder must inject QA and Remote Input runtimes"
    exit 1
}


$fcitxSource = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "platforms/linux/host/src/fcitx5.rs")
$installer = $fcitxSource.IndexOf('pub fn ensure_plugin_installed')
$prepared = $fcitxSource.IndexOf('pub fn prepare_fcitx5')
if ($installer -lt 0 -or $prepared -lt 0 -or $installer -gt $prepared) {
    Write-Error "Linux fcitx5 readiness must run before the hotkey listener"
    exit 1
}

$uiSource = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "crates/desktop-ui/src/lib.rs")
foreach ($action in @('ShowQa', 'HideQa', 'ShowSelectionPreview', 'HideSelectionPreview')) {
    if ($uiSource -notmatch ("HostAction::{0}" -f $action)) {
        Write-Error "GPUI must handle '$action'"
    }
}
if ($mainSource -notmatch 'DesktopEvent::Action' -or $mainSource -notmatch 'openless_ui::run' -or
    $mainSource -notmatch 'DesktopEvent::SelectionPressed' -or
    $uiSource -notmatch 'HostMessage::SelectionEdge' -or
    $mainSource -match '/api/events|/api/invoke|serve_dir|OPENLESS_QT_NATIVE_TOKEN') {
    Write-Error "Linux desktop must route typed host events to GPUI"
}

# Linux's first-run screen must be a real client of the Core credential and
# provider modules. These calls are intentionally checked together: a status-
# only screen or a local-model-only shortcut is not a usable setup path.
foreach ($providerToken in @(
    'provider_descriptors',
    'list_channels',
    'create_channel',
    'rename_channel',
    'set_channel_provider_type',
    'set_channel_enabled',
    'reorder_channels',
    'set_active_provider',
    'set_credential',

    'delete_channel'
)) {
    if ($mainSource -notmatch [regex]::Escape($providerToken)) {
        Write-Error "Linux command surface is missing Core operation '$providerToken'"
        exit 1
    }
}
if ($mainSource -notmatch '(?s)provider\s*\.validate\(' -or
    $mainSource -notmatch '(?s)provider\s*\.list_models\(') {
    Write-Error "Linux command surface must validate and list models through ProviderApi"
    exit 1
}
if ($mainSource -match 'ASR_PRESETS|LLM_PRESETS|OMNI_PRESETS|https://[^\s\"]+/v1') {
    Write-Error "Linux UI must not own provider endpoint/model/auth defaults"
    exit 1
}

if ($selectionSource -match 'preview cannot safely retain|replacement cannot be safely reverted') {
    Write-Error "Linux Selection PreviewConfirm/revert must not fall back to Unsupported"
    exit 1
}

# QA branching (answer versus edit/Selection Voice) belongs to QaService. The
# Linux adapter may execute the provider request and bind the opaque native
# selection ticket, but it must not rediscover product intent or disposition.
$qaTestMarker = $qaSource.IndexOf('#[cfg(test)]', [System.StringComparison]::Ordinal)
$qaProduction = if ($qaTestMarker -ge 0) { $qaSource.Substring(0, $qaTestMarker) } else { $qaSource }
if ($qaProduction -notmatch 'answer_qa_with_context' -or
    $qaProduction -match 'SelectionVoiceDisposition|SelectionVoiceIntent|edit_instruction_mode|resolve_disposition') {
    Write-Error "Linux QA adapter must remain provider/recording/selection effects only"
    exit 1
}

# Browser authentication and TLS have one owner, while the platform sessions
# decode canonical frames. Only Core tracks the sequence of accepted audio.
foreach ($adapter in @($remoteSource, $desktopRemote)) {
    if ($adapter -notmatch 'transport::start\(' -or
        $adapter -notmatch 'browser::authenticate_ws_hello\(' -or
        $adapter -notmatch 'RemoteFrameCodec::decode\(' -or
        $adapter -match 'TlsAcceptor|TcpListener::bind') {
        throw 'Desktop remote sessions must use the shared TLS listener, browser authentication and Core frame codec'
    }
}
if ($sharedTransport -notmatch 'TlsAcceptor::from\(' -or
    $sharedTransport -notmatch 'openless_remote_tls::load_or_create\(' -or
    $sharedBrowser -notmatch '\.authenticate\(') {
    throw 'The desktop transport must load the server identity, terminate TLS and authenticate through Core'
}
foreach ($sourceText in @($remoteSource, $desktopRemote, $sharedTransport, $sharedBrowser)) {
    if ($sourceText -match 'RemoteStreamSequence|next_sequence|expected_sequence') {
        throw 'Remote Input adapters must not retain Core sequence policy'
    }
}

$legacyPreferenceWriters = @(
    'set_preferences',
    'set_preferences_validated',
    'set_preferences_preserving_style',
    'set_preferences_preserving_style_validated'
)
$legacyGate = '#\[cfg\(test\)\]\s*pub\(crate\) fn {0}\s*\('
foreach ($method in $legacyPreferenceWriters) {
    if ($coreApi -notmatch ($legacyGate -f $method)) {
        Write-Error "Legacy preferences writer '$method' must remain crate-private and test-only"
        exit 1
    }
    if ($coreApi -match ("pub\s+fn\s+{0}\s*\(" -f $method)) {
        Write-Error "Legacy preferences writer '$method' is exposed on the public Core facade"
        exit 1
    }
}

Write-Output "Linux host public surface gate passed (facade/DTO/event/host-interface/fixture only)."
