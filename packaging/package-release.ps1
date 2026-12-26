# Package only the portable app and its public documentation. Run after make-preview.ps1.
[CmdletBinding()]
param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\orchard.exe'),
    [string]$Preview = (Join-Path $PSScriptRoot '..\target\Orchard-preview.html'),
    [string]$Destination = (Join-Path $PSScriptRoot '..\dist')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$entries = [ordered]@{
    'START-HERE.txt' = Join-Path $PSScriptRoot 'START-HERE.txt'
    'Orchard-Finder.cmd' = Join-Path $PSScriptRoot 'Orchard-Finder.cmd'
    'Orchard-Finder-Enable.cmd' = Join-Path $PSScriptRoot 'Orchard-Finder-Enable.cmd'
    'Orchard-Finder-Disable.cmd' = Join-Path $PSScriptRoot 'Orchard-Finder-Disable.cmd'
    'orchard.exe' = $Executable
    'Orchard-preview.html' = $Preview
}
foreach ($name in @(
    'README.md', 'LICENSE', 'THIRD-PARTY-NOTICES.txt', 'assets/fonts/OFL.txt',
    'docs/guide.md', 'docs/gallery.md', 'docs/menu-m.png', 'docs/screenshot.png',
    'docs/computer-dark.png', 'docs/desktop-light.png', 'docs/desktop-dark.png',
    'docs/finder-fullscreen.png', 'docs/finder-options.png', 'docs/tags.png',
    'docs/dock-left.png', 'docs/mission-control.png', 'docs/split-view.png',
    'docs/spotlight.png', 'docs/control-center.png'
)) {
    $entries.Add($name, (Join-Path $root $name))
}
foreach ($file in $entries.Values) {
    $source = Get-Item -LiteralPath $file
    if ($source.PSIsContainer -or $source.Length -eq 0 -or
        ($source.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a non-empty local file at $file"
    }
}

$folder = [IO.Directory]::CreateDirectory([IO.Path]::GetFullPath($Destination)).FullName
$zip = Join-Path $folder 'Orchard-windows-x64.zip'
$sums = Join-Path $folder 'SHA256SUMS.txt'
if ((Test-Path -LiteralPath $zip) -or (Test-Path -LiteralPath $sums)) {
    throw 'Output already exists. Choose a new folder with -Destination.'
}
$archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($entry in $entries.GetEnumerator()) {
        $item = $archive.CreateEntry($entry.Key, [IO.Compression.CompressionLevel]::Optimal)
        $item.LastWriteTime = [DateTimeOffset]::new(2000,1,1,0,0,0,[TimeSpan]::Zero)
        $source = [IO.File]::OpenRead((Get-Item -LiteralPath $entry.Value).FullName)
        try {
            $data = $item.Open()
            try { $source.CopyTo($data) } finally { $data.Dispose() }
        } finally {
            $source.Dispose()
        }
    }
} finally {
    $archive.Dispose()
}
$check = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    if ($check.Entries.Count -ne $entries.Count) { throw 'Incomplete archive' }
    foreach ($item in $check.Entries) {
        $stream = $item.Open()
        try {
            $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
            $expected = (Get-FileHash -LiteralPath $entries[$item.FullName] -Algorithm SHA256).Hash
            if ($actual -ne $expected) { throw "Checksum mismatch for $($item.FullName)" }
        } finally {
            $stream.Dispose()
        }
    }
} finally {
    $check.Dispose()
}
$digest = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
$line = "$digest  Orchard-windows-x64.zip"
[IO.File]::WriteAllText($sums, $line + [char]10, [Text.Encoding]::ASCII)
Write-Output "Verified $($entries.Count) files in $zip"
Write-Output $line
