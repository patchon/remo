# remo's program check, the guest's side (tools/suite/live_program.py): the sessions of one account
# on this computer, and which of them run one program or a desktop. Run as an administrator by
# whatever the caller has for running a script there (the lab: its lab_suite.sh program-guest).
# One line each, KIND|..., on standard output:
#
#   session|ID|STATE     each session of the account: Active, Disc, ...
#   program|ID|PROCESS   each process of the program in one of them: the session and the process id
#   desktop|ID           each of them that has the desktop's shell, Explorer
#   done|                at the end, so that nothing running is told from nothing said
#   error|WHAT
param([Parameter(Mandatory)][string]$Account, [Parameter(Mandatory)][string]$Program)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
try {
  $sessions = @{}
  # quser exits 1 where nobody is signed in, and says it on standard error.
  $rows = & { $ErrorActionPreference = 'Continue'; quser 2>$null }
  foreach ($row in $rows) {
    if ($row -match "^[ >]$([regex]::Escape($Account))\s.*?\s(\d+)\s+(\w+)\s") {
      $sessions[[int]$Matches[1]] = $true
      "session|$($Matches[1])|$($Matches[2])"
    }
  }
  foreach ($one in Get-Process -Name $Program, explorer -ErrorAction SilentlyContinue) {
    if (-not $sessions[$one.SessionId]) { continue }
    if ($one.ProcessName -eq 'explorer') { "desktop|$($one.SessionId)" }
    else { "program|$($one.SessionId)|$($one.Id)" }
  }
  'done|'
} catch {
  "error|$($_.Exception.Message)"
}
exit 0
