# remo's folder check, the guest's side on Windows (tools/suite/live_folder.py): what this session
# has of the folder the page shares, copied out of it by Windows' own copying and hashed, and
# whether anything there can be changed; or with -Gone the wait until it is not there any more.
#
# Run in a Windows guest as the account whose session has the folder, since a redirected drive is
# that session's alone, by whatever the caller has for running a script there (the lab: its own
# lab_suite.sh folder-guest). One line each, KIND|..., on standard output or to -Out:
#
#   there|MS                    how long the folder took to be there
#   listed|COUNT|MS             every file and folder in it, walked
#   big|MS                      the file -Big copied by cmd's copy
#   copied|MS                   the whole folder copied by Copy-Item (CopyFile, as Explorer's)
#   file|PATH|SIZE|SHA256       each file of the copy, PATH in base64 of its UTF-8
#   kept|WHAT                   new, append, rename or delete, refused
#   changed|WHAT                or not
#   missing|yes                 a file that is not there is said to be not there
#   gone|SECONDS                with -Gone
#   error|WHAT
param([string]$Out, [string]$Share = 'work', [string]$Big = 'big.bin', [string]$Probe = 's1000.bin', [int]$WaitSeconds = 30, [switch]$Gone)

$ErrorActionPreference = 'Stop'
$lines = New-Object System.Collections.Generic.List[string]
function Say([string]$line) { $lines.Add($line) }
$there = "\\tsclient\$Share"
$copy = Join-Path $env:TEMP 'remo-folder-check'

function Try-Change([string]$what, [scriptblock]$change) {
  try { & $change | Out-Null; Say "changed|$what" }
  catch { if ($_.Exception.Message -match 'denied') { Say "kept|$what" } else { Say "error|${what}: $($_.Exception.Message)" } }
}

try {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  if ($Gone) {
    while ((Test-Path $there) -and $clock.Elapsed.TotalSeconds -lt $WaitSeconds) { Start-Sleep -Milliseconds 250 }
    if (Test-Path $there) { Say 'error|the folder is still there' } else { Say "gone|$([int]$clock.Elapsed.TotalSeconds)" }
  } else {
    while (-not (Test-Path $there) -and $clock.Elapsed.TotalSeconds -lt $WaitSeconds) { Start-Sleep -Milliseconds 100 }
    if (-not (Test-Path $there)) { throw 'no folder of the page''s is in this session' }
    Say "there|$($clock.ElapsedMilliseconds)"
    $clock.Restart()
    $all = @(Get-ChildItem -LiteralPath $there -Recurse -Force)
    Say "listed|$($all.Count)|$($clock.ElapsedMilliseconds)"
    if (Test-Path $copy) { Remove-Item -LiteralPath $copy -Recurse -Force }
    New-Item -ItemType Directory $copy | Out-Null
    $clock.Restart()
    cmd /c "copy /y ""$there\$Big"" ""$copy\$Big""" | Out-Null
    Say "big|$($clock.ElapsedMilliseconds)"
    $clock.Restart()
    Get-ChildItem -LiteralPath $there -Force | Where-Object { $_.Name -ne $Big } |
      ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $copy -Recurse -Force }
    Say "copied|$($clock.ElapsedMilliseconds)"
    foreach ($file in Get-ChildItem -LiteralPath $copy -Recurse -Force -File) {
      $path = $file.FullName.Substring($copy.Length + 1).Replace('\', '/')
      $name = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($path))
      Say "file|$name|$($file.Length)|$((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLower())"
    }
    Try-Change 'new' { Set-Content -LiteralPath "$there\new.txt" 'x' }
    Try-Change 'append' { Add-Content -LiteralPath "$there\$Probe" 'x' }
    Try-Change 'rename' { Rename-Item -LiteralPath "$there\$Probe" 'other.bin' }
    Try-Change 'delete' { Remove-Item -LiteralPath "$there\$Probe" }
    Say "missing|$(if (Test-Path "$there\not-there.txt") { 'no' } else { 'yes' })"
  }
} catch {
  Say "error|$($_.Exception.Message)"
}
if (Test-Path $copy) { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }
if ($Out) { [IO.File]::WriteAllLines($Out, $lines) } else { $lines }
