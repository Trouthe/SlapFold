# Uses an old Slapfold on a real Windows desktop, and lets it replace itself. Run tests/update/build.sh first.
# It installs things and moves the mouse, so it is meant for the build machine.
$ErrorActionPreference = "Stop"
if (-not $env:CI) { Write-Host "This is meant for the build machine."; exit 1 }
$root = (Resolve-Path "$PSScriptRoot/../..").Path
Set-Location $root
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Threading;
public static class Hand {
  public struct P { public int X, Y; } public struct R { public int L, T, Right, B; }
  [DllImport("user32")] public static extern bool SetProcessDPIAware();
  [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32")] static extern bool ClientToScreen(IntPtr w, ref P p);
  [DllImport("user32")] static extern bool GetClientRect(IntPtr w, out R r);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32")] static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
  // Build machines like to report their own problems in the middle of the screen.
  public static void Tidy() {
    foreach (var t in new[] { "Performance Options", "System Properties" }) { var w = FindWindow("#32770", t); if (w != IntPtr.Zero) PostMessage(w, 0x10, IntPtr.Zero, IntPtr.Zero); }
  }
  // The middle of the Update button, if there is one.
  public static Point Spot(IntPtr w) { var p = new P(); R r; GetClientRect(w, out r); ClientToScreen(w, ref p); return new Point(p.X + r.Right - 55, p.Y + 66); }
  public static void Click(int x, int y) {
    SetCursorPos(x, y); Thread.Sleep(150); mouse_event(2, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(80); mouse_event(4, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(80); SetCursorPos(5, 500);
  }
  public static bool Blue(int x, int y) {
    using (var b = new Bitmap(1, 1)) using (var g = Graphics.FromImage(b)) { g.CopyFromScreen(x, y, 0, 0, new Size(1, 1)); var c = b.GetPixel(0, 0); return c.B > 190 && c.R < 100; }
  }
  public static void Shot(string file, int w, int h) { using (var b = new Bitmap(w, h)) using (var g = Graphics.FromImage(b)) { g.CopyFromScreen(0, 0, 0, 0, b.Size); b.Save(file); } }
}
"@
[void][Hand]::SetProcessDPIAware()
Add-Type -AssemblyName System.Windows.Forms
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$script:failed = 0
function Check($what, $ok) { if ($ok) { Write-Host "ok    $what" } else { Write-Host "FAIL  $what"; $script:failed++ } }
function Shot($name) { [Hand]::Tidy(); [Hand]::Shot("$root\out\shots\$name.png", $screen.Width, $screen.Height) }
function Wait-For($seconds, $test) {
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) { [Hand]::Tidy(); if (& $test) { return $true }; Start-Sleep -Milliseconds 200 }
  return $false
}
$app = Join-Path $env:LOCALAPPDATA "Slapfold\slapfold.exe"
function Version { (Get-Item $app).VersionInfo.ProductVersion }
function Player { @(Get-CimInstance Win32_Process -Filter "Name='slapfold.exe'" | Where-Object { $_.CommandLine -like "*--player*" } | ForEach-Object { $_.ProcessId }) }
function Window { Get-Process slapfold -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -eq "Slapfold" } | Select-Object -First 1 }
function Find-Button {
  [void](Wait-For 25 { Window })
  Start-Sleep 1
  $script:spot = [Hand]::Spot((Window).MainWindowHandle)
}
function Open-App { Start-Process $app; Find-Button }
function News { [Hand]::Blue($spot.X - 28, $spot.Y - 10) }
function Close-App { $w = Window; [void]$w.CloseMainWindow(); [void]$w.WaitForExit(5000) }

$server = Start-Process (Get-Command python).Source "tests/update/server.py", "out/site" -PassThru -WindowStyle Hidden -RedirectStandardError "$root\out\server.log"
(New-Object -ComObject Shell.Application).MinimizeAll()

$setup = Get-ChildItem out/old/*.exe | Select-Object -First 1
Start-Process $setup.FullName "/S" -Wait
Check "the old version is in place" ((Version) -like "0.1.0*")
$desktop = [Environment]::GetFolderPath("Desktop")
$cats, $taxes = "Cats", "Taxes" | ForEach-Object { (New-Item -ItemType Directory -Force (Join-Path $desktop $_)).FullName }
$picture = "$root\src-tauri\icons\icon.png"
Start-Process $app "set", "`"$picture`"", "`"$cats`"", "foil", "24" -Wait -WindowStyle Hidden
Start-Process $app "set", "`"$picture`"", "`"$taxes`"", "sticker" -Wait -WindowStyle Hidden
$list = Join-Path $env:LOCALAPPDATA "Trouthe\Slapfold\folders.json"
$before = Get-Content $list -Raw

Write-Host "-- nothing released yet"
Open-App
Start-Sleep 3
Shot "1-no-release"
Check "it asked and was told there is nothing" ([bool](Select-String -Path out/server.log -Pattern "GET /latest.json.* 404"))
Check "and says nothing about it" (-not (News))
Close-App

foreach ($trick in "forged", "renamed") {
  Write-Host "-- a $trick update"
  Copy-Item "out/$trick.json" out/site/latest.json -Force
  Open-App
  Check "it says there is a newer version" (Wait-For 8 { News })
  if ($trick -eq "forged") { Shot "2-news" }
  [Hand]::Click($spot.X, $spot.Y)
  Start-Sleep 7
  Shot "3-$trick"
  Check "the $trick one is refused, and nothing changed" ((Version) -like "0.1.0*")
  Check "the app carries on" ([bool](Window))
  Check "and offers it again" (News)
  Close-App
}

Write-Host "-- a real update"
Copy-Item out/good.json out/site/latest.json -Force
Open-App
Check "it says there is a newer version" (Wait-For 8 { News })
[Hand]::Click($spot.X - 75, $spot.Y)
Start-Sleep -Milliseconds 500
Check "Later hides it" (-not (News))
Close-App
Open-App
Check "until the app is opened again" (Wait-For 8 { News })
[void](Wait-For 10 { Player })
$oldPlayer = Player
$oldWindow = (Window).Id
Write-Host "  player $oldPlayer, window $oldWindow"
[Hand]::Click($spot.X, $spot.Y)
Start-Sleep -Milliseconds 1800
Shot "5-downloading"
Start-Sleep -Milliseconds 2600
Shot "5-installing"
Check "the new version is in place" (Wait-For 40 { (Test-Path $app) -and (Version) -like "0.1.1*" })
Check "it opened again by itself" (Wait-For 25 { $w = Window; $w -and $w.Id -ne $oldWindow })
Check "the stickers are moved by the new version now" (Wait-For 15 { $p = @(Player); $p.Count -eq 1 -and $oldPlayer -notcontains $p[0] })
Check "the list is still there" ((Get-Content $list -Raw) -eq $before)
Check "and so are the stickers" ((Test-Path "$cats\desktop.ini") -and (Test-Path "$taxes\desktop.ini"))
Find-Button
Start-Sleep 3
Shot "6-updated"
Check "and there is nothing newer" (-not (News))
Write-Host "  player $(Player), window $((Window).Id)"
Close-App
foreach ($f in $cats, $taxes) { Start-Process $app "undo", "`"$f`"" -Wait -WindowStyle Hidden }
Check "undo still works" (@($cats, $taxes | Where-Object { Get-ChildItem -Force $_ }).Count -eq 0)

Stop-Process -Id $server.Id -ErrorAction SilentlyContinue
Write-Host "--- server"; Get-Content out/server.log | ForEach-Object { $_.Substring(0, [math]::Min(160, $_.Length)) }
if ($failed) { Write-Host "$failed failed"; exit 1 }
