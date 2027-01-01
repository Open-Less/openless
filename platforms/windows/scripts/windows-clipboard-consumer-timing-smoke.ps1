param(
  [int]$ConsumerDelayMs = 250,
  [int]$RestoreDelayMs = 150,
  [string]$InsertedText = "OPENLESS_DICTATED_TEXT",
  [string]$PreviousText = "OPENLESS_OLDER_CLIPBOARD"
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-smoke.ps1")
Assert-DisposableSmokeAccount
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies @("System.Windows.Forms") @"
using System;
using System.Threading;
using System.Windows.Forms;

public sealed class DelayedClipboardReader {
  private readonly Thread thread;
  private string observed;
  private Exception failure;

  public DelayedClipboardReader(int delayMs) {
    thread = new Thread(() => {
      try {
        Thread.Sleep(delayMs);
        if (Clipboard.ContainsText()) {
          observed = Clipboard.GetText();
        }
      } catch (Exception ex) {
        failure = ex;
      }
    });
    thread.SetApartmentState(ApartmentState.STA);
  }

  public void Start() {
    thread.Start();
  }

  public string JoinAndGetResult() {
    thread.Join();
    if (failure != null) {
      throw failure;
    }
    return observed;
  }
}
"@

$sequence = Set-SmokeClipboard $InsertedText
$reader = [DelayedClipboardReader]::new($ConsumerDelayMs)
$reader.Start()

Start-Sleep -Milliseconds $RestoreDelayMs
Set-SmokeClipboard $PreviousText $sequence | Out-Null
$observedText = $reader.JoinAndGetResult()
if ($observedText -cne $InsertedText -and $observedText -cne $PreviousText) {
  throw 'Clipboard consumer saw an unexpected value.'
}
$result = [pscustomobject]@{
  consumerDelayMs = $ConsumerDelayMs
  restoreDelayMs = $RestoreDelayMs
  insertedText = $InsertedText
  previousText = $PreviousText
  observedText = $observedText
  matchedInserted = ($observedText -eq $InsertedText)
}
$result | ConvertTo-Json -Compress
