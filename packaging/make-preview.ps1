# Rebuild the offline browser preview using the screenshots from the Rust preview example.
param(
    [string]$Images = (Join-Path $PSScriptRoot '..\target\preview'),
    [string]$Output = (Join-Path $PSScriptRoot '..\target\Orchard-preview.html')
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Images).Path
$template = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'preview-template.html'), [Text.Encoding]::UTF8)
$icon = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot '..\assets\orchard.ico'))
$encodedIcon = $null
for ($i = 0; $i -lt [BitConverter]::ToUInt16($icon,4); $i++) {
    $record = 6 + 16 * $i
    if ($icon[$record] -eq 64) {
        $size = [BitConverter]::ToInt32($icon, $record + 8)
        $offset = [BitConverter]::ToInt32($icon, $record + 12)
        $encodedIcon = [Convert]::ToBase64String($icon,$offset,$size)
        break
    }
}
if (-not $encodedIcon -or -not $encodedIcon.StartsWith('iVBOR')) { throw 'Expected a 64-pixel PNG in orchard.ico' }
$frames = [ordered]@{}
function Add-PreviewFrame([string]$Key, [string]$Source) {
    $png = [IO.File]::ReadAllBytes((Join-Path $root ($Source + '.png')))
    if ($png.Length -lt 24 -or $png[0] -ne 137) { throw "Invalid frame $Source" }
    $frames.Add($Key, 'data:image/png;base64,' + [Convert]::ToBase64String($png))
}
$ids = [regex]::Matches($template,'(?m)^\s*\["([a-z0-9-]+)",\s*"')
if ($ids.Count -ne 13) { throw 'Unexpected list of slides' }
foreach ($slide in $ids) {
    $id = $slide.Groups[1].Value
    foreach ($tone in 'light','dark') {
        $key = "$tone-$id"
        Add-PreviewFrame $key ($key.Replace('finder-computer','desktop-computer'))
        if ($id.StartsWith('finder-')) {
            $name = $key.Replace('-finder-','-fullscreen-')
            $suffixes = if ($id -eq 'finder-computer') { '', '-portrait', '-narrow', '-wide', '-ultra' } else { '', '-wide' }
            foreach ($suffix in $suffixes) { Add-PreviewFrame ($name + $suffix) ($name + $suffix) }
        }
    }
}
if ($frames.Count -ne 56) { throw 'Incomplete preview' }
$html = $template.Replace('__ICON__', $encodedIcon).Replace('/*__FRAMES__*/{}', (ConvertTo-Json -InputObject $frames -Compress))
$file = [IO.Path]::GetFullPath($Output)
if ([IO.Path]::GetExtension($file) -ne '.html') { throw 'Output must be an HTML file' }
[IO.File]::WriteAllText($file, $html, [Text.UTF8Encoding]::new($false))
Write-Output "Built $file with $($frames.Count) images"
