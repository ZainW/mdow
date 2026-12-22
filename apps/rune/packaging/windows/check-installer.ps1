# Check the installer on a real Windows desktop, as CI does: it replaces the Electron app, starts,
# draws, opens a document from Explorer, and uninstalls without leaving anything behind.
#
# It installs and removes Mdow for the current user, so don't run it on a PC you use Mdow on.
param(
  [Parameter(Mandatory)] [string] $Setup,
  [Parameter(Mandatory)] [string] $Version,
  # Mdow-Setup-1.16.3.exe, to check the upgrade from it.
  [string] $Electron,
  [string] $Shots = "$env:TEMP\mdow-shots"
)
$ErrorActionPreference = 'Stop'

function Check([string] $what, [bool] $ok) {
  if (-not $ok) { throw "FAILED: $what" }
  Write-Host "ok  $what"
}
function Run([string] $exe, [string[]] $arguments) {
  # Mdow and the installers are window apps, which PowerShell doesn't wait for by itself.
  $p = Start-Process $exe -ArgumentList $arguments -PassThru
  if (-not $p.WaitForExit(180000)) { $p.Kill(); throw "$exe $arguments didn't end" }
  $p.ExitCode
}
function Shoot([string] $name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bitmap = [System.Drawing.Bitmap]::new($b.Width, $b.Height)
  [System.Drawing.Graphics]::FromImage($bitmap).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bitmap.Save("$Shots\$name.png")
}
function Windows-Open { @(Get-Process mdow -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0) }

New-Item -ItemType Directory -Force $Shots | Out-Null
$app = "$env:LOCALAPPDATA\Programs\Mdow"
$exe = "$app\mdow.exe"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Mdow.lnk"
$uninstallKeys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$old = "$uninstallKeys\587c24db-0e64-52f4-8dff-df28e5659a39"

if ($Electron) {
  Run $Electron '/S' | Out-Null
  Check 'the Electron app is installed' (Test-Path $old)
  Get-Process Mdow -ErrorAction SilentlyContinue | Stop-Process -Force
}

Check 'setup succeeds' ((Run $Setup @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$Shots\setup.log`"")) -eq 0)
Check 'mdow.exe is installed' (Test-Path $exe)
Check 'it carries its version' ((Get-Item $exe).VersionInfo.ProductVersion -like "$Version*")
Check 'the Start menu has it' ((New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath -eq $exe)
if ($Electron) { Check 'the Electron app is gone' (-not (Test-Path $old)) }
foreach ($ext in '.md', '.markdown', '.mdx', '.html', '.htm') {
  $ids = (Get-Item "HKCU:\Software\Classes\$ext\OpenWithProgids").Property
  Check "$ext can open with it" (@($ids -like 'Mdow.*').Count -eq 1)
}

$docs = New-Item -ItemType Directory -Force "$env:TEMP\mdow docs"
$first = "$docs\first page.md"
$second = "$docs\second page.md"
Set-Content $first "# First page`n`nSee [the second](second%20page.md).`n`n``````rust`nfn main() {}`n```````n"
Set-Content $second "# Second page`n`n``````mermaid`nflowchart LR`n  A[Windows] --> B[Mdow]`n```````n"

Check 'it draws without a window' ((Run $exe @('--snap', "`"$Shots\snap.png`"", '--size', '1200x800', '--settle', "`"$second`"")) -eq 0)
Check 'the picture is there' ((Get-Item "$Shots\snap.png").Length -gt 5000)

# As Explorer does it: the command the file type names, with the path in place of %1.
$command = (Get-ItemProperty 'HKCU:\Software\Classes\Mdow.Document\shell\open\command').'(default)'
function Open-Document([string] $path) {
  $null = $command -match '^"([^"]+)" (.*)$'
  Start-Process $Matches[1] -ArgumentList $Matches[2].Replace('%1', $path)
}
$clock = [System.Diagnostics.Stopwatch]::StartNew()
Open-Document $first
while ((Windows-Open).Count -eq 0 -and $clock.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 20 }
Check "a window opens ($($clock.ElapsedMilliseconds) ms)" ((Windows-Open).Count -eq 1)
Start-Sleep 5
Shoot 'first'
Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out System.Drawing.Rectangle ltrb);
'@ -ReferencedAssemblies System.Drawing.Primitives
$r = [System.Drawing.Rectangle]::Empty
[Win.Api]::GetWindowRect((Windows-Open)[0].MainWindowHandle, [ref] $r) | Out-Null
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
# GetWindowRect fills left, top, right and bottom, which Rectangle calls X, Y, Width and Height.
Check "the window ($($r.X),$($r.Y) to $($r.Width),$($r.Height)) is within the screen ($($screen.Right)x$($screen.Bottom))" `
  ($r.X -ge 0 -and $r.Y -ge 0 -and $r.Width -le $screen.Right -and $r.Height -le $screen.Bottom)
Open-Document $second
Start-Sleep 5
Shoot 'second'
Check 'the second document went to the window already open' (@(Get-Process mdow).Count -eq 1)
$mdow = Get-Process mdow
Write-Host "    memory: $([math]::Round($mdow.WorkingSet64 / 1MB)) MB"
$mdow.CloseMainWindow() | Out-Null
Check 'closing the window ends it' ($mdow.WaitForExit(15000))
Check 'settings are in AppData' (Test-Path "$env:APPDATA\Mdow\settings.json")

Check 'uninstall succeeds' ((Run "$app\unins000.exe" @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')) -eq 0)
for ($i = 0; $i -lt 50 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 200 }
Check 'the app folder is gone' (-not (Test-Path $app))
Check 'the shortcut is gone' (-not (Test-Path $shortcut))
Check 'its file types are gone' (-not (Test-Path 'HKCU:\Software\Classes\Mdow.Document'))
Check 'its settings key is gone' (-not (Test-Path 'HKCU:\Software\Mdow'))
