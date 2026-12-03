#Requires -Version 5.1
param([string]$InstallDir)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$defaultBin = Join-Path $env:USERPROFILE '.grok\bin'
$configDir = Join-Path $env:APPDATA 'GrokApp'
$configPath = Join-Path $configDir 'config.json'
$installedPath = Join-Path $configDir 'installed-cli.txt'

# Locate the original user's CLI without running it or changing its configuration.
if ((Test-Path -LiteralPath (Join-Path $defaultBin 'grok.exe') -PathType Leaf) -or
    (Get-Command grok.exe -CommandType Application -ErrorAction SilentlyContinue)) { exit 0 }
if (Test-Path -LiteralPath $installedPath -PathType Leaf) {
    $previousGrok = [IO.File]::ReadAllText($installedPath).Trim()
    if ($previousGrok -and (Test-Path -LiteralPath $previousGrok -PathType Leaf)) { exit 0 }
}
if (Test-Path -LiteralPath $configPath -PathType Leaf) {
    try {
        $configuredGrok = (Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json).grok_path
        if ($configuredGrok -and (Test-Path -LiteralPath $configuredGrok -PathType Leaf)) { exit 0 }
    } catch {
        Write-Verbose 'Could not read the configured Grok CLI path.'
    }
}

if (-not $InstallDir) { $InstallDir = $defaultBin }
if ($InstallDir -notmatch '^[A-Za-z]:\\' -or $InstallDir -match '[;%"<>|*?]') { exit 2 }
try {
    $grokBin = [IO.Path]::GetFullPath($InstallDir)
    $grokExe = Join-Path $grokBin 'grok.exe'
    [IO.Directory]::CreateDirectory($grokBin) | Out-Null
    # Stage beside the destination so the final move is atomic.
    $stageExe = Join-Path $grokBin ("grok-setup-" + [Guid]::NewGuid().ToString('N') + '.exe')
    [IO.File]::Create($stageExe).Dispose()
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 2
}

function Assert-GrokSignature([string]$Exe) {
    $signature = Microsoft.PowerShell.Security\Get-AuthenticodeSignature -LiteralPath $Exe
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.GetNameInfo('SimpleName', $false) -notin @('X Corp.', 'xAI LLC')) {
        throw 'Grok CLI did not have a valid xAI publisher signature.'
    }
}

try {
    Import-Module (Join-Path $PSHOME 'Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1')
    if (Test-Path -LiteralPath $grokExe -PathType Leaf) {
        Assert-GrokSignature $grokExe
    } else {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
        $downloaded = $false
        foreach ($baseUrl in @('https://storage.googleapis.com/grok-build-public-artifacts/cli', 'https://x.ai/cli')) {
            try {
                $manifest = (Invoke-WebRequest -Uri "$baseUrl/stable" -UseBasicParsing -TimeoutSec 15).Content
                if ($manifest -is [byte[]]) { $manifest = [Text.Encoding]::UTF8.GetString($manifest) }
                $version = $manifest.Trim()
                if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid Grok stable version.' }
                $url = "$baseUrl/grok-$version-windows-x86_64.exe"
                if (Test-Path -LiteralPath $curl -PathType Leaf) {
                    & $curl -q --fail --silent --location --proto '=https' --proto-redir '=https' `
                        --retry 2 --retry-max-time 120 --connect-timeout 15 --speed-time 25 --speed-limit 8192 `
                        --max-time 600 --output $stageExe $url
                    if ($LASTEXITCODE -ne 0) { throw "Windows curl download failed ($LASTEXITCODE)." }
                } else {
                    Invoke-WebRequest -Uri $url -UseBasicParsing -TimeoutSec 180 -OutFile $stageExe
                }
                Assert-GrokSignature $stageExe
                $downloaded = $true
                break
            } catch {
                [Console]::Error.WriteLine($_.Exception.Message)
            }
        }
        if (-not $downloaded) { throw 'Could not download a signed Grok CLI.' }
        try {
            [IO.File]::Move($stageExe, $grokExe)
        } catch [IO.IOException] {
            if (-not (Test-Path -LiteralPath $grokExe -PathType Leaf)) { throw }
            Assert-GrokSignature $grokExe
        }
    }

    # The current desktop process can discover a custom directory before PATH refreshes.
    [IO.Directory]::CreateDirectory($configDir) | Out-Null
    [IO.File]::WriteAllText($installedPath, $grokExe)

    $pathKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $userPath = $pathKey.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $binOnPath = $userPath -split ';' | Where-Object {
            [Environment]::ExpandEnvironmentVariables($_.Trim().Trim('"')).TrimEnd('\') -eq $grokBin.TrimEnd('\')
        }
        if (-not $binOnPath) {
            $updatedPath = (@($userPath, $grokBin) | Where-Object { $_ }) -join ';'
            $kind = if ($pathKey.GetValueNames() -contains 'Path') { $pathKey.GetValueKind('Path') } else { 'String' }
            $pathKey.SetValue('Path', $updatedPath, $kind)
        }
    } finally {
        $pathKey.Dispose()
    }
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
} finally {
    if (Test-Path -LiteralPath $stageExe) { Remove-Item -LiteralPath $stageExe -Force }
}
