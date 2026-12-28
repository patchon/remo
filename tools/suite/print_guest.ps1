# remo's print check, the guest's side (tools/suite/live_print.py): documents printed in this
# Windows session on the printer the page put there ("remo ..."), or with -Gone the wait until it
# is not there any more.
#
# Run in a Windows guest as the account whose session has the printer, since a redirected printer
# is that session's alone, by whatever the caller has for running a script there (the lab: its own
# lab_suite.sh print-guest). One line each, KIND|..., on standard output or to -Out:
#
#   printer|NAME|DRIVER|PORT        the printer of the page's, once it is there
#   printed|JOB|PAGES|PAPER         each document handed to Windows' spooler
#   gone|SECONDS                    with -Gone, how long the printer took to go
#   error|WHAT
#
# What it prints is computed as live_print.py's document_lines() computes it: line n of job j is
# "remo job j line n" and a number, (j * 7919 + n * 104729) mod 1000003, 40 lines a page.
param([string]$Out, [int]$WaitSeconds = 40, [int]$Jobs = 2, [int]$Pages = 2, [string]$Paper = 'A4', [switch]$Gone)

$ErrorActionPreference = 'Stop'
$lines = New-Object System.Collections.Generic.List[string]
function Say([string]$line) { $lines.Add($line) }
function Mine { Get-Printer -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'remo*' } | Select-Object -First 1 }

function Show-Document([string]$printer, [int]$job) {
  Add-Type -AssemblyName System.Drawing
  $script:at = 0
  $script:job = $job
  $total = 40 * $Pages
  $doc = New-Object System.Drawing.Printing.PrintDocument
  $doc.PrinterSettings.PrinterName = $printer
  $doc.DocumentName = "remo check $job"
  # No window of Windows' own while it prints.
  $doc.PrintController = New-Object System.Drawing.Printing.StandardPrintController
  foreach ($size in $doc.PrinterSettings.PaperSizes) { if ($size.PaperName -eq $Paper) { $doc.DefaultPageSettings.PaperSize = $size } }
  $font = New-Object System.Drawing.Font 'Consolas', 11
  $doc.add_PrintPage({
    param($from, $e)
    for ($row = 0; $row -lt 40 -and $script:at -lt $total; $row++) {
      $script:at++
      $n = $script:at
      $number = ($script:job * 7919 + $n * 104729) % 1000003
      $e.Graphics.DrawString("remo job $($script:job) line $n $number", $font, [System.Drawing.Brushes]::Black, 80, 80 + 22 * $row)
    }
    $e.HasMorePages = $script:at -lt $total
  })
  $doc.Print()
  Say "printed|$job|$Pages|$($doc.DefaultPageSettings.PaperSize.PaperName)"
}

try {
  $began = Get-Date
  $until = $began.AddSeconds($WaitSeconds)
  if ($Gone) {
    while ((Mine) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 250 }
    if (Mine) { Say 'error|the printer is still there' } else { Say "gone|$([int]((Get-Date) - $began).TotalSeconds)" }
  } else {
    while (-not (Mine) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 250 }
    $printer = Mine
    if (-not $printer) { throw 'no printer of the page''s is in this session' }
    Say "printer|$($printer.Name)|$($printer.DriverName)|$($printer.PortName)"
    for ($job = 1; $job -le $Jobs; $job++) { Show-Document $printer.Name $job }
  }
} catch {
  Say "error|$($_.Exception.Message)"
}
if ($Out) { [IO.File]::WriteAllLines($Out, $lines) } else { $lines }
