function Ensure-OpenLessCredentialNative {
  if ("OpenLessCredentialNative" -as [type]) {
    return
  }

  Add-Type @"
using System;
using System.Runtime.InteropServices;

public static class OpenLessCredentialNative {
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CredRead(string target, UInt32 type, UInt32 reservedFlag, out IntPtr credentialPtr);

  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CredWrite(ref OpenLessCredentialNativeCredential credential, UInt32 flags);

  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CredDelete(string target, UInt32 type, UInt32 flags);

  [DllImport("advapi32.dll", SetLastError = true)]
  public static extern void CredFree(IntPtr buffer);
}

[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
public struct OpenLessCredentialNativeCredential {
  public UInt32 Flags;
  public UInt32 Type;
  public string TargetName;
  public string Comment;
  public System.Runtime.InteropServices.ComTypes.FILETIME LastWritten;
  public UInt32 CredentialBlobSize;
  public IntPtr CredentialBlob;
  public UInt32 Persist;
  public UInt32 AttributeCount;
  public IntPtr Attributes;
  public string TargetAlias;
  public string UserName;
}
"@
}

function Test-SmokeCredential($Target) {
  $ptr = [IntPtr]::Zero
  if ([OpenLessCredentialNative]::CredRead($Target, 1, 0, [ref]$ptr)) {
    [OpenLessCredentialNative]::CredFree($ptr)
    return $true
  }
  $code = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
  if ($code -ne 1168) { throw "Cannot confirm an empty verification vault (Win32=$code)." }
  return $false
}

function Write-SmokeCredential($Smoke, $Account, $Password) {
  if ($Smoke.Bundle -cnotmatch '^com\.openless\.verify\.[0-9a-f-]{36}$') {
    throw "Refusing a non-verification credential domain."
  }
  $target = "$Account.$($Smoke.Bundle)"
  if (Test-SmokeCredential $target) { throw "Refusing to replace an existing verification credential." }
  $bytes = [Text.Encoding]::Unicode.GetBytes($Password)
  $blob = [IntPtr]::Zero
  if ($bytes.Length -gt 0) {
    $blob = [Runtime.InteropServices.Marshal]::AllocHGlobal($bytes.Length)
    [Runtime.InteropServices.Marshal]::Copy($bytes, 0, $blob, $bytes.Length)
  }

  try {
    $credential = [OpenLessCredentialNativeCredential]::new()
    $credential.Flags = 0
    $credential.Type = 1
    $credential.TargetName = $target
    $credential.Comment = "OpenLess smoke"
    $credential.CredentialBlobSize = $bytes.Length
    $credential.CredentialBlob = $blob
    $credential.Persist = 1 # CRED_PERSIST_SESSION
    $credential.AttributeCount = 0
    $credential.Attributes = [IntPtr]::Zero
    $credential.TargetAlias = ""
    $credential.UserName = $Account
    $ok = [OpenLessCredentialNative]::CredWrite([ref]$credential, 0)
    if (-not $ok) {
      $errorCode = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
      throw (New-Object ComponentModel.Win32Exception($errorCode, "Write Windows Credential Manager entry $target failed"))
    }
    $Smoke.Credentials.Push($target)
  } finally {
    if ($blob -ne [IntPtr]::Zero) {
      [Array]::Clear($bytes, 0, $bytes.Length)
      [Runtime.InteropServices.Marshal]::Copy($bytes, 0, $blob, $bytes.Length)
      [Runtime.InteropServices.Marshal]::FreeHGlobal($blob)
    }
  }
}

function Clear-SmokeCredentials($Smoke) {
  $failed = 0
  while ($Smoke.Credentials.Count) {
    $target = $Smoke.Credentials.Pop()
    if (-not [OpenLessCredentialNative]::CredDelete($target, 1, 0)) {
      if ([Runtime.InteropServices.Marshal]::GetLastWin32Error() -ne 1168) { $failed++ }
    }
  }
  if ($failed) { throw "Unable to remove $failed verification credentials for $($Smoke.Bundle)." }
}

function Set-SmokeCredentials($Smoke, $Path, $AsrProvider, [switch]$RequireArk) {
  # The caller supplies a test fixture. Never discover credentials from the
  # installed app or log their contents, even on JSON parse failure.
  $fixture = $null
  if ($Path) {
    try {
      $fixture = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    } catch {
      throw "Cannot read the supplied smoke credential fixture."
    }
  }
  $asr = $fixture.providers.asr.volcengine
  $ark = $fixture.providers.llm.ark
  $providers = @{ asr = @{}; llm = @{} }
  if ($AsrProvider -eq 'volcengine') {
    if ([string]::IsNullOrWhiteSpace($asr.appKey) -or [string]::IsNullOrWhiteSpace($asr.accessKey)) {
      throw "Supply -CredentialsPath with test Volcengine appKey and accessKey."
    }
    $providers.asr.volcengine = $asr
  }
  if (-not [string]::IsNullOrWhiteSpace($ark.apiKey)) {
    $providers.llm.ark = $ark
  } elseif ($RequireArk) {
    throw "Supply -CredentialsPath with a test Ark apiKey."
  } else {
    Write-Warning "No test Ark key supplied. Polishing may be unavailable."
  }
  $json = @{
    version = 1
    active = @{ asr = $AsrProvider; llm = 'ark' }
    providers = $providers
  } | ConvertTo-Json -Depth 12 -Compress
  Ensure-OpenLessCredentialNative
  $generation = [guid]::NewGuid().ToString()
  $chunks = 0
  for ($start = 0; $start -lt $json.Length; $start += $length) {
    $length = [Math]::Min(1000, $json.Length - $start)
    if ([char]::IsHighSurrogate($json[$start + $length - 1])) { $length-- }
    Write-SmokeCredential $Smoke "credentials.v1.chunk.$generation.$chunks" $json.Substring($start, $length)
    $chunks++
  }
  $head = @{
    openless_credentials_storage = 'chunked'; version = 1; generation = $generation; chunks = $chunks
  } | ConvertTo-Json -Compress
  Write-SmokeCredential $Smoke 'credentials.v1' $head
}
