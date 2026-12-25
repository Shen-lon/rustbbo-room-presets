# Run once with Rustbbo closed. Only copies, never overwrites or removes a file.
[CmdletBinding(SupportsShouldProcess)]
param([string]$PluginsPath = $PSScriptRoot)
$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath $PluginsPath).FullName
if (-not (Test-Path -LiteralPath (Join-Path $root 'building-tools.plugin') -PathType Leaf)) {
    throw 'Place building-tools.plugin and this script in the Rustbbo plugins folder first, or pass -PluginsPath.'
}
$old = Join-Path $root 'room-presets-ghost-test.data'
$new = Join-Path $root 'building-tools.data'
foreach ($dir in @($old, $new)) {
    if ((Test-Path -LiteralPath $dir) -and
        ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Use ordinary plugin data folders without links or junctions.'
    }
}
$jobs = @()
if (Test-Path -LiteralPath $old -PathType Container) {
    foreach ($save in Get-ChildItem -LiteralPath $old -File -Filter '*.json') {
        $jobs += [PSCustomObject]@{ Source = $save.FullName; Destination = Join-Path $new $save.Name }
    }
}
$settings = Join-Path $root 'room-presets-ghost-test.settings.json'
if (Test-Path -LiteralPath $settings -PathType Leaf) {
    $jobs += [PSCustomObject]@{ Source = $settings; Destination = Join-Path $root 'building-tools.settings.json' }
}
if ($jobs.Count -eq 0) { throw 'No old saves or settings were found in this plugins folder.' }
$copied = 0
foreach ($job in $jobs) {
    if ((Get-Item -LiteralPath $job.Source -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        Write-Warning "Skipped a link at $($job.Source)"
    } elseif (Test-Path -LiteralPath $job.Destination) {
        Write-Output "Kept existing file $($job.Destination)"
    } elseif ($PSCmdlet.ShouldProcess($job.Destination, 'Copy old file')) {
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($job.Destination))
        [IO.File]::Copy($job.Source, $job.Destination, $false)
        $copied++
    }
}
Write-Output "Copied $copied files. All original files are unchanged."
