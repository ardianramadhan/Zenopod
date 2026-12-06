# Kompilasi helper Windows (helper/ZenoBridge.cs -> helper/ZenoBridge.exe) dengan compiler C# bawaan
# Windows (.NET Framework 4). Tidak butuh Visual Studio / SDK: referensi WinRT dari C:\Windows\System32\WinMetadata.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$framework = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
$metadata = Join-Path $env:WINDIR 'System32\WinMetadata'
$refs = @(
    'System.Runtime.dll', 'System.Runtime.WindowsRuntime.dll', 'System.Management.dll', 'System.Web.Extensions.dll', 'System.Core.dll', 'Microsoft.CSharp.dll'
) | ForEach-Object { '/r:' + (Join-Path $framework $_) }
$refs += @('Windows.Foundation', 'Windows.Media', 'Windows.Devices', 'Windows.UI', 'Windows.Storage', 'Windows.Graphics', 'Windows.Globalization', 'Windows.ApplicationModel') |
    ForEach-Object { '/r:' + (Join-Path $metadata "$_.winmd") }
$source = Join-Path $root 'helper\ZenoBridge.cs'
$out = Join-Path $root 'helper\ZenoBridge.exe'
& (Join-Path $framework 'csc.exe') /nologo /target:exe /platform:x64 /optimize+ "/out:$out" @refs $source
if ($LASTEXITCODE -ne 0) { throw "Kompilasi helper gagal ($LASTEXITCODE)" }
"OK: $out ($([math]::Round((Get-Item $out).Length / 1KB)) KB)"
