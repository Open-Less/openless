#requires -Version 5.1
# The installer substitutes the two hashes and the immutable DLL name at build time.
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Install','Remove','Rollback')][string]$Operation)

$ErrorActionPreference = 'Stop'
$identity = '{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}'
$com = "SOFTWARE\Classes\CLSID\$identity"
$tip = "SOFTWARE\Microsoft\CTF\TIP\$identity"
$ownership = 'SOFTWARE\OpenLessGpuiDev\InputService'
$root = [IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'), 'OpenLess GPUI Dev')
$name = '@DLL_NAME@'
$hashes = @{ x64 = '@HASH_X64@'; x86 = '@HASH_X86@' }
$views = @{ x64 = 'Registry64'; x86 = 'Registry32' }
$arches = @('x64','x86')

function Get-ServerPath([string]$Arch, [string]$File) {
    if ($File -notmatch '^OpenLessIme-[A-Za-z0-9.+_-]+\.dll$') { throw 'Invalid TSF owner record.' }
    # MSI owns the source files. A separate immutable copy keeps already-loaded
    # servers valid across repair, upgrade rollback and a skipped optional action.
    return [IO.Path]::Combine($root, 'windows-ime', $Arch, "registered-$File")
}

function Assert-Payload([string]$Arch, [switch]$Stage) {
    $path = Get-ServerPath $Arch $name
    $source = [IO.Path]::Combine($root, 'windows-ime', $Arch, $name)
    foreach ($item in @($root, "$root\windows-ime", "$root\windows-ime\$Arch", $source)) {
        if ([IO.File]::GetAttributes($item) -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing a redirected TSF installation: $item"
        }
    }
    if ($Stage -and ![IO.File]::Exists($path)) {
        if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne $hashes[$Arch]) {
            throw "Invalid $Arch installation source."
        }
        [IO.File]::Copy($source, $path, $false)
    }
    if (([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $hashes[$Arch]) {
        throw "Unexpected $Arch TSF payload."
    }
}

# The shared DLL deletes a per-user CLSID and rewrites a machine-wide TIP.
# Only admit an absent pair or the exact pair recorded by our previous install.
# During a transition the two registry views may temporarily differ.
function Get-Servers([switch]$AfterRemoval) {
    $servers = @{}
    $hasProfile = $false
    foreach ($arch in $arches) {
        $view = [Microsoft.Win32.RegistryView]($views[$arch])
        $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $view)
        $user = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', $view)
        try {
            $userKey = $user.OpenSubKey($com)
            if ($userKey) {
                $userKey.Dispose()
                throw 'An existing user COM registration takes precedence.'
            }
            foreach ($hive in @($machine, $user)) {
                $tipKey = $hive.OpenSubKey($tip)
                if ($tipKey) { $hasProfile = $true; $tipKey.Dispose() }
            }
            $class = $machine.OpenSubKey($com)
            if (!$class) { continue }
            $class.Dispose()
            $server = $machine.OpenSubKey("$com\InprocServer32")
            if (!$server) { throw "Incomplete $arch COM registration." }
            try {
                $value = $server.GetValue('', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                if (!$value) { throw "Unknown $arch COM server." }
                $servers[$arch] = $value
            } finally { $server.Dispose() }
        } finally {
            $machine.Dispose()
            $user.Dispose()
        }
    }
    if (!$AfterRemoval -and !$servers.Count -and $hasProfile) { throw 'An unclaimed TSF profile already exists.' }
    return $servers
}

function Assert-Ownership([hashtable]$Servers, [string]$Owner, [switch]$Transition) {
    if (!$Transition -and $Servers.Count -eq 1) { throw 'Only one TSF registry view is present.' }
    foreach ($arch in $Servers.Keys) {
        $path = $Servers[$arch]
        if ($Owner -and $path -eq (Get-ServerPath $arch $Owner)) { continue }
        if ($Transition -and $path -eq (Get-ServerPath $arch $name)) { continue }
        throw "Another installation owns the $arch TSF service."
    }
}

function Invoke-Server([string]$Arch, [switch]$Remove) {
    Assert-Payload $Arch
    $folder = if ($Arch -eq 'x86') { 'SysWOW64' } else { 'System32' }
    $program = [IO.Path]::Combine([Environment]::GetFolderPath('Windows'), $folder, 'regsvr32.exe')
    $path = Get-ServerPath $Arch $name
    $arguments = if ($Remove) { '/s /u "{0}"' -f $path } else { '/s "{0}"' -f $path }
    $process = Start-Process -FilePath $program -ArgumentList $arguments -Wait -PassThru -WorkingDirectory $root
    if ($process.ExitCode -ne 0) {
        # The first /u may already have removed the shared speech category.
        # The DLL still executes its per-view COM cleanup in that case.
        if ($Remove -and !(Get-Servers -AfterRemoval).ContainsKey($Arch)) { return }
        throw "TSF $Arch returned $($process.ExitCode)."
    }
}

function Switch-Server([string]$Arch, [string]$Previous, [string]$Next) {
    $view = [Microsoft.Win32.RegistryView]($views[$Arch])
    $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $view)
    try {
        $server = $machine.OpenSubKey("$com\InprocServer32", $true)
        if (!$server) { throw "Missing $Arch registration." }
        try {
            if ($server.GetValue('') -ne (Get-ServerPath $Arch $Previous)) {
                throw "The $Arch TSF owner changed during upgrade."
            }
            $server.SetValue('', (Get-ServerPath $Arch $Next), [Microsoft.Win32.RegistryValueKind]::String)
        } finally { $server.Dispose() }
    } finally { $machine.Dispose() }
}

function Remove-PrivatePair([string]$File) {
    if (!($File -match '-([0-9A-F]{12})([0-9A-F]{12})\.dll$')) { return }
    $tags = @{ x64 = $Matches[1]; x86 = $Matches[2] }
    foreach ($arch in $arches) {
        $registered = Get-ServerPath $arch $File
        $files = @($registered)
        if ($File -ne $name) {
            # NSIS retains previous versioned source files. MSI removes its own.
            $files += [IO.Path]::Combine($root, 'windows-ime', $arch, $File)
        }
        foreach ($path in $files) {
            try {
                if (![IO.File]::Exists($path)) { continue }
                if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) { continue }
                $digest = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
                if ($digest.Substring(0, 12) -eq $tags[$arch]) { [IO.File]::Delete($path) }
            } catch { Write-Warning "Retaining in-use developer DLL: $path" }
        }
    }
}

function Update-Service {
    if (![Environment]::Is64BitProcess -or $PSScriptRoot -ne $root) {
        throw 'The TSF helper requires the fixed 64-bit Program Files location.'
    }
    $machine = [Microsoft.Win32.Registry]::LocalMachine
    $key = $machine.OpenSubKey($ownership)
    $owner = ''
    $rollback = ''
    if ($key) {
        try {
            $owner = [string]$key.GetValue('Owner')
            $rollback = [string]$key.GetValue('Restore')
        } finally { $key.Dispose() }
    }
    if ($Operation -eq 'Rollback' -and $rollback -ne $name) { return }
    if ($Operation -eq 'Remove' -and $owner -ne $name) { return }
    $before = Get-Servers
    Assert-Ownership $before $owner
    if ($Operation -eq 'Remove' -and !$before.Count) { return }
    if ($Operation -ne 'Remove' -and !$before.Count) {
        # Respect an installed release even if its TSF component was disabled or removed.
        foreach ($hive in @($machine, [Microsoft.Win32.Registry]::CurrentUser)) {
            $release = $hive.OpenSubKey('SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\OpenLess')
            if ($release) { $release.Dispose(); return }
        }
        foreach ($folder in @('ProgramFiles','ProgramFilesX86','LocalApplicationData')) {
            if ([IO.File]::Exists([IO.Path]::Combine([Environment]::GetFolderPath($folder), 'OpenLess', 'openless.exe'))) { return }
        }
    }
    foreach ($arch in $arches) { Assert-Payload $arch -Stage:($Operation -ne 'Remove') }
    $key = $machine.CreateSubKey($ownership)
    try {
        if ($Operation -eq 'Remove') {
            $key.SetValue('Restore', $name)
            foreach ($arch in @('x86','x64')) {
                $current = Get-Servers
                Assert-Ownership $current $owner -Transition
                if ($current[$arch] -eq (Get-ServerPath $arch $name)) { Invoke-Server $arch -Remove }
            }
            if ((Get-Servers -AfterRemoval).Count) { throw 'TSF still references this installation.' }
            $key.DeleteValue('Owner', $false)
            Remove-PrivatePair $name
            return
        }

        $changed = @()
        try {
            foreach ($arch in $arches) {
                $current = Get-Servers
                Assert-Ownership $current $owner -Transition
                if ($current[$arch] -ne $before[$arch]) { throw 'Registration changed during installation.' }
                if ($current[$arch] -eq (Get-ServerPath $arch $name)) { continue }
                if ($before.Count) {
                    Switch-Server $arch $owner $name
                } else {
                    Invoke-Server $arch
                }
                $changed += $arch
            }
            $current = Get-Servers
            if ($current.Count -ne 2) { throw 'Both registry views are required.' }
            Assert-Ownership $current $name
            $key.DeleteValue('Restore', $false)
            $key.SetValue('Owner', $name)
            if ($before.Count -and $owner -ne $name) { Remove-PrivatePair $owner }
        } catch {
            # Only unwind our own successful writes on a fresh install. Never call
            # DllUnregisterServer if the other architecture belongs to a different owner.
            if ($before.Count) {
                foreach ($arch in $changed) {
                    Switch-Server $arch $name $owner
                }
            } else {
                foreach ($arch in $changed) {
                    $current = Get-Servers
                    Assert-Ownership $current $name -Transition
                    if ($current[$arch] -eq (Get-ServerPath $arch $name)) { Invoke-Server $arch -Remove }
                }
            }
            throw
        }
    } finally { $key.Dispose() }
}

$mutex = [Threading.Mutex]::new($false, 'Global\OpenLessGpuiDev-InputService')
try {
    try { $locked = $mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $locked = $true }
    if (!$locked) { throw 'Another developer installer is updating the input service.' }
    Update-Service
} catch {
    Write-Warning "OpenLess GPUI Dev: $($_.Exception.Message) Native input fallback remains available."
    exit 1
} finally {
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
