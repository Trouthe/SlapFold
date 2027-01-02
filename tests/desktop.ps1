# Uses Slapfold on a real Windows desktop: installs it, puts moving stickers on folders, and looks at the screen.
# Meant for a build machine. It moves the mouse and makes folders on the desktop.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
$out = Join-Path $root "out"
New-Item -ItemType Directory -Force $out | Out-Null
$failed = @()
function Check($what, $ok) {
  Write-Host $(if ($ok) { "ok    $what" } else { "FAIL  $what" })
  if (-not $ok) { $script:failed += $what }
}

Add-Type -ReferencedAssemblies System.Drawing, System.Windows.Forms -TypeDefinition @"
using System; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class Desk {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
  delegate bool Each(IntPtr w, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder s, int n);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr w, out Rect r);
  [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32")] static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32")] public static extern bool SetProcessDPIAware();
  [DllImport("kernel32")] static extern bool QueryProcessCycleTime(IntPtr p, out ulong n);
  public static ulong Cycles(IntPtr p) { ulong n; QueryProcessCycleTime(p, out n); return n; }
  public static void Ctrl(bool down) { keybd_event(0x11, 0, down ? 0u : 2u, UIntPtr.Zero); }
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32")] static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
  // Build machines like to report their own problems in the middle of the screen.
  public static bool Tidy() {
    var any = false;
    foreach (var t in new[] { "Performance Options", "System Properties" }) { var w = FindWindow("#32770", t); any |= w != IntPtr.Zero && PostMessage(w, 0x10, IntPtr.Zero, IntPtr.Zero); }
    return any;
  }
  // Windows counts an unseen border of about 8 pixels as part of the window.
  public static bool Fits(IntPtr w, Rectangle area) { Rect r; area.Inflate(10, 10); return GetWindowRect(w, out r) && area.Contains(Rectangle.FromLTRB(r.L, r.T, r.R, r.B)); }
  public static List<Rectangle> Stickers() {
    var all = new List<Rectangle>();
    EnumWindows((w, l) => {
      var s = new StringBuilder(64); GetClassName(w, s, 64); Rect r;
      if (s.ToString() == "SlapfoldSticker" && IsWindowVisible(w) && GetWindowRect(w, out r)) all.Add(Rectangle.FromLTRB(r.L, r.T, r.R, r.B));
      return true;
    }, IntPtr.Zero);
    all.Sort((a, b) => a.X != b.X ? a.X - b.X : a.Y - b.Y);
    return all;
  }
  public static Bitmap Shot(Rectangle r) {
    var b = new Bitmap(r.Width, r.Height, PixelFormat.Format32bppArgb);
    using (var g = Graphics.FromImage(b)) g.CopyFromScreen(r.Location, Point.Empty, r.Size);
    return b;
  }
  public static double Gap(Bitmap a, Bitmap b) {
    double n = 0;
    for (int y = 0; y < a.Height; y++) for (int x = 0; x < a.Width; x++) {
      var p = a.GetPixel(x, y); var q = b.GetPixel(x, y);
      n += Math.Abs(p.R - q.R) + Math.Abs(p.G - q.G) + Math.Abs(p.B - q.B);
    }
    return n / (a.Width * a.Height * 3);
  }
  public static void Move(int x, int y) { SetCursorPos(x, y); mouse_event(1, 0, 0, 0, UIntPtr.Zero); }
  public static void Button(bool down) { mouse_event(down ? 2u : 4u, 0, 0, 0, UIntPtr.Zero); }
  public static void ShowDesktop() { keybd_event(0x5B, 0, 0, UIntPtr.Zero); keybd_event(0x44, 0, 0, UIntPtr.Zero); keybd_event(0x44, 0, 2, UIntPtr.Zero); keybd_event(0x5B, 0, 2, UIntPtr.Zero); }
}
"@
[void][Desk]::SetProcessDPIAware()
Add-Type -AssemblyName System.Windows.Forms
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function Tidy { if ([Desk]::Tidy()) { Write-Host "  (closed a message from the build machine)"; Start-Sleep 1 } }
function Save($name) { $b = [Desk]::Shot($screen); $b.Save((Join-Path $out "$name.png")); $b.Dispose() }
function Wait-For($seconds, $test) {
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) { Tidy; if (& $test) { return $true }; Start-Sleep -Milliseconds 100 }
  return $false
}
function Moves($r) {
  Tidy
  $a = [Desk]::Shot($r); Start-Sleep -Milliseconds 700; $b = [Desk]::Shot($r)
  $g = [Desk]::Gap($a, $b); $a.Dispose(); $b.Dispose(); return $g
}

# Ordinary processor times miss work this short, so cycles are counted instead. Percent of one core.
$speed = (Get-CimInstance Win32_Processor | Select-Object -First 1).MaxClockSpeed * 1e6
function Cost($process, $seconds) {
  $a = [Desk]::Cycles($process.Handle); Start-Sleep $seconds; $b = [Desk]::Cycles($process.Handle)
  return ($b - $a) / $seconds / $speed * 100
}
# Drags from one spot to another. Returns how many stickers were showing halfway.
function Drag($x, $y, $tx, $ty, $shot) {
  Tidy
  [Desk]::Move($x, $y); Start-Sleep -Milliseconds 300
  [Desk]::Button($true); Start-Sleep -Milliseconds 120
  for ($i = 1; $i -le 20; $i++) { [Desk]::Move($x + ($tx - $x) * $i / 20, $y + ($ty - $y) * $i / 20); Start-Sleep -Milliseconds 15 }
  Start-Sleep -Milliseconds 100
  if ($shot) { Save $shot }
  $n = [Desk]::Stickers().Count
  [Desk]::Button($false)
  [void](Wait-For 4 { [Desk]::Stickers().Count -eq 3 })
  Start-Sleep 1
  return $n
}
function Near($x, $y) { @([Desk]::Stickers() | Where-Object { [math]::Abs($_.X + 24 - $x) -lt 90 -and [math]::Abs($_.Y + 24 - $y) -lt 90 }) }
function LoginItem { (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).Slapfold }

Write-Host "Windows $([Environment]::OSVersion.Version), screen $($screen.Width)x$($screen.Height), explorer: $((Get-Process explorer -ErrorAction SilentlyContinue | Measure-Object).Count)"
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep 1
Save "1-before"

# Install it the way people do, without the questions.
$setup = Get-ChildItem "$root/src-tauri/target/release/bundle/nsis/*.exe" | Select-Object -First 1
Write-Host "$($setup.Name): $([math]::Round($setup.Length / 1MB, 1)) MB"
Start-Process $setup.FullName "/S" -Wait
$app = Join-Path $env:LOCALAPPDATA "Slapfold\slapfold.exe"
Check "the installer puts the app in place" (Test-Path $app)
Write-Host "app: $([math]::Round((Get-Item $app).Length / 1MB, 1)) MB"

$desktop = [Environment]::GetFolderPath("Desktop")
$picture = "$root/src-tauri/icons/icon.png"
# The shortcut looks just like the stickers, and Explorer may sort the icons again at any time.
Remove-Item (Join-Path $desktop "Slapfold.lnk") -ErrorAction SilentlyContinue
$folders = "Cats", "Holiday", "Taxes" | ForEach-Object { (New-Item -ItemType Directory -Force (Join-Path $desktop $_)).FullName }
Start-Sleep 1
$log = Join-Path $out "player.txt"
foreach ($f in $folders) {
  $p = Start-Process $app -ArgumentList "set", "`"$picture`"", "`"$f`"", "foil", "24" -Wait -PassThru -WindowStyle Hidden
  Check "a sticker goes on $(Split-Path $f -Leaf)" ($p.ExitCode -eq 0)
}
Start-Sleep 1
Save "2-still"

$env:SLAPFOLD_LOUD = "1"
$player = Start-Process $app "--player" -PassThru -RedirectStandardOutput $log
$here = Wait-For 15 { [Desk]::Stickers().Count -eq 3 }
Start-Sleep 1
Save "3-moving"
Check "three stickers are on the desktop" $here
if ($here) {
  $r = [Desk]::Stickers()
  $r | ForEach-Object { Write-Host "  at $($_.X),$($_.Y) size $($_.Width)" }
  $g = Moves $r[0]
  Check "they move ($([math]::Round($g, 2)))" ($g -gt 0.5)

  # What it costs
  $used = Cost $player 5
  $player.Refresh()
  Write-Host ("  {0:n2}% of one core, {1:n1} MB private, {2:n1} MB in use" -f $used, ($player.PrivateMemorySize64 / 1MB), ($player.WorkingSet64 / 1MB))

  # A window on top hides them, and they stop working
  $form = New-Object System.Windows.Forms.Form
  $form.StartPosition = "Manual"; $form.FormBorderStyle = "None"; $form.BackColor = "Navy"; $form.Bounds = $screen; $form.ShowInTaskbar = $false
  $form.Show(); $form.Activate(); [System.Windows.Forms.Application]::DoEvents()
  Start-Sleep 1; [System.Windows.Forms.Application]::DoEvents()
  Save "4-covered"
  $b = [Desk]::Shot($r[0]); $c = $b.GetPixel(24, 24); $b.Dispose()
  Check "a window covers them completely" ($c.R -eq 0 -and $c.G -eq 0 -and $c.B -eq 128)
  $used = Cost $player 4
  Write-Host ("  covered: {0:n2}% of one core" -f $used)
  $form.Close(); [System.Windows.Forms.Application]::DoEvents()
  Start-Sleep 1
  Check "they carry on when it closes" ((Moves $r[0]) -gt 0.5)

  # Drag one while another window is in front, which is when Windows is the least helpful
  $form = New-Object System.Windows.Forms.Form
  $form.StartPosition = "Manual"; $form.Bounds = New-Object System.Drawing.Rectangle 700, 480, 260, 160
  $form.Show(); $form.Activate(); [System.Windows.Forms.Application]::DoEvents(); Start-Sleep 1
  $one = $r | Sort-Object Y | Select-Object -Skip 1 -First 1
  $during = Drag ($one.X + 24) ($one.Y + 24) 520 300 "5-dragging"
  $form.Close(); [System.Windows.Forms.Application]::DoEvents()
  Save "6-dropped"
  Check "the dragged sticker hides while it moves" ($during -eq 2)
  $there = Near 520 300
  Check "it comes back where it was dropped" ($there.Count -eq 1)
  if ($there.Count -eq 1) { Check "and moves there" ((Moves $there[0]) -gt 0.5) }

  # Select two and drag them together
  $top = [Desk]::Stickers() | Sort-Object Y | Select-Object -First 1
  [Desk]::Move($top.X + 24, $top.Y + 24); [Desk]::Button($true); [Desk]::Button($false); Start-Sleep -Milliseconds 700
  [Desk]::Ctrl($true); [Desk]::Move($there[0].X + 24, $there[0].Y + 24); [Desk]::Button($true); [Desk]::Button($false); [Desk]::Ctrl($false)
  Start-Sleep -Milliseconds 700
  $during = Drag ($top.X + 24) ($top.Y + 24) ($top.X + 224) ($top.Y + 104) "6-dragging-two"
  Save "6-dropped-two"
  Check "two selected stickers hide together" ($during -eq 1)
  Check "and both land in the right place" ((Near ($top.X + 224) ($top.Y + 104)).Count -eq 1 -and (Near 720 380).Count -eq 1)

  # Something that has no sticker
  $during = Drag 38 30 850 120
  Check "stickers stay put while something else is dragged" ($during -eq 3)

  # Something wipes one
  $ini = Join-Path $folders[0] "desktop.ini"
  Remove-Item -Force $ini
  Check "a wiped sticker comes back by itself" (Wait-For 25 { Test-Path $ini })
  Remove-Item -Force $ini; Start-Sleep 17
  Check "but not when it goes twice, in case someone meant it" (-not (Test-Path $ini))
  Check "and then nothing moves on that folder either" ([Desk]::Stickers().Count -eq 2)
  Start-Process $app -ArgumentList "set", "`"$picture`"", "`"$($folders[0])`"", "foil", "24" -Wait -WindowStyle Hidden
  Check "until someone puts it on again" (Wait-For 10 { [Desk]::Stickers().Count -eq 3 })

  # Win+D
  [Desk]::Move(5, 5)
  [Desk]::ShowDesktop(); Start-Sleep 2
  Save "7-show-desktop"
  Check "they stay when everything else is swept aside" ([Desk]::Stickers().Count -eq 3 -and (Moves ([Desk]::Stickers()[0])) -gt 0.5)
}

# Explorer starts again
Stop-Process -Name explorer -Force
if (-not (Wait-For 10 { Get-Process explorer -ErrorAction SilentlyContinue })) { Start-Process explorer }
Check "they come back after Explorer restarts" (Wait-For 25 { [Desk]::Stickers().Count -eq 3 })
Start-Sleep 1
Save "8-explorer-again"

Start-Process $app "--stop" -Wait
Check "the player stops when asked" ($player.WaitForExit(3000))

# Opening the app starts the player again, now and after every restart
$window = Start-Process $app "`"$picture`"" -PassThru; $asked = Get-Date
# Its window covers some of them, and those wait until they can be seen.
Check "opening the app starts the stickers" (Wait-For 20 { [Desk]::Stickers().Count -ge 1 })
Write-Host "  after $([math]::Round(((Get-Date) - $asked).TotalSeconds, 1)) s"
Start-Sleep 5; $window.Refresh()
Save "9-app"
Check "the app fits on a small screen" ([Desk]::Fits($window.MainWindowHandle, [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea))
Check "they will start at login" ((LoginItem) -like "*slapfold.exe*--player")

# Right-click a picture while the app is open
$item = (New-Object -ComObject Shell.Application).NameSpace("$root\docs").ParseName("hero.png")
$verb = $item.Verbs() | Where-Object { ($_.Name -replace "&") -eq "Make a folder sticker" }
Check "pictures offer to become a sticker" ($null -ne $verb)
if ($verb) { $verb.DoIt() }
Start-Sleep 5
Save "9-right-click"
Check "and it goes to the window that is already open" (@(Get-Process slapfold).Count -eq 2)
$window.Refresh(); [void]$window.CloseMainWindow()
Check "the app closes" ($window.WaitForExit(5000))
Check "stickers carry on without it" (Wait-For 5 { [Desk]::Stickers().Count -eq 3 })

# Undo, and take it all off again
foreach ($f in $folders) { Start-Process $app -ArgumentList "undo", "`"$f`"" -Wait -WindowStyle Hidden }
Check "undo leaves nothing behind" (@($folders | Where-Object { Get-ChildItem -Force $_ }).Count -eq 0)
Check "the player stops by itself when nothing is left" (Wait-For 5 { -not (Get-Process slapfold -ErrorAction SilentlyContinue) })
Start-Sleep 1
Save "10-undone"

Start-Process (Join-Path $env:LOCALAPPDATA "Slapfold\uninstall.exe") "/S" -Wait
Check "it uninstalls" (Wait-For 15 { -not (Test-Path $app) })
Check "and no longer starts at login" (-not (LoginItem))
Check "and leaves the menu for pictures" (-not (Test-Path "HKCU:\Software\Classes\SystemFileAssociations\image\shell\Slapfold"))
Remove-Item -Recurse -Force $folders

Write-Host "`n--- player"
Get-Content $log -ErrorAction SilentlyContinue | Select-Object -First 60
if ($failed) { Write-Host "`n$($failed.Count) failed"; exit 1 }
