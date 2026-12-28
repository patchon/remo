# remo's license check, the guest's side (tools/suite/live_license.py): the Remote Desktop
# licences this computer's own licence server has issued. Run as an administrator by whatever the
# caller has for running a script there (the lab: its lab_suite.sh license-guest). One line each,
# KIND|..., on standard output:
#
#   server|MODE                             how the session host licenses: PerDevice, PerUser, other
#   license|HARDWARE|NAME|EXPIRES           each licence issued: the hardware ID in hexadecimal,
#                                           the computer's name and the day it ends
#   error|WHAT
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
try {
  $setting = Get-CimInstance -Namespace root/cimv2/TerminalServices -ClassName Win32_TerminalServiceSetting
  # Win32_TerminalServiceSetting's LicensingType.
  $mode = switch ($setting.LicensingType) { 2 { 'PerDevice' } 4 { 'PerUser' } default { "other ($_)" } }
  "server|$mode"
  foreach ($one in Get-CimInstance -ClassName Win32_TSIssuedLicense) {
    "license|$($one.sHardwareId)|$($one.sIssuedToComputer)|$($one.ExpirationDate.ToString('yyyy-MM-dd'))"
  }
} catch {
  "error|$($_.Exception.Message)"
}
