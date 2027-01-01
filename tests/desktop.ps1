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
function Save($name) { $b = [Desk]::Shot($screen); $b.Save((Join-Path $out "$name.png")); $b.Dispose() }
function Wait-For($seconds, $test) {
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) { if (& $test) { return $true }; Start-Sleep -Milliseconds 100 }
  return $false
}
function Moves($r) {
  $a = [Desk]::Shot($r); Start-Sleep -Milliseconds 700; $b = [Desk]::Shot($r)
  $g = [Desk]::Gap($a, $b); $a.Dispose(); $b.Dispose(); return $g
}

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
  $player.Refresh(); $cpu = $player.TotalProcessorTime.TotalMilliseconds
  Start-Sleep 6
  $player.Refresh(); $used = ($player.TotalProcessorTime.TotalMilliseconds - $cpu) / 6000 * 100
  Write-Host ("  {0:n2}% of one core, {1:n1} MB private, {2:n1} MB in use" -f $used, ($player.PrivateMemorySize64 / 1MB), ($player.WorkingSet64 / 1MB))

  # A window on top hides them, and they stop working
  $form = New-Object System.Windows.Forms.Form
  $form.StartPosition = "Manual"; $form.FormBorderStyle = "None"; $form.BackColor = "Navy"; $form.Bounds = $screen; $form.ShowInTaskbar = $false
  $form.Show(); $form.Activate(); [System.Windows.Forms.Application]::DoEvents()
  Start-Sleep 1; [System.Windows.Forms.Application]::DoEvents()
  Save "4-covered"
  $b = [Desk]::Shot($r[0]); $c = $b.GetPixel(24, 24); $b.Dispose()
  Check "a window covers them completely" ($c.R -eq 0 -and $c.G -eq 0 -and $c.B -eq 128)
  $player.Refresh(); $cpu = $player.TotalProcessorTime.TotalMilliseconds
  Start-Sleep 4
  $player.Refresh(); $used = ($player.TotalProcessorTime.TotalMilliseconds - $cpu) / 4000 * 100
  Write-Host ("  covered: {0:n2}% of one core" -f $used)
  $form.Close(); [System.Windows.Forms.Application]::DoEvents()
  Start-Sleep 1
  Check "they carry on when it closes" ((Moves $r[0]) -gt 0.5)

  # Drag one to an empty spot
  $from = $r[0]; $x = $from.X + 24; $y = $from.Y + 24; $tx = $x + 420; $ty = $y + 260
  [Desk]::Move($x, $y); Start-Sleep -Milliseconds 300
  [Desk]::Button($true); Start-Sleep -Milliseconds 120
  for ($i = 1; $i -le 20; $i++) { [Desk]::Move($x + ($tx - $x) * $i / 20, $y + ($ty - $y) * $i / 20); Start-Sleep -Milliseconds 15 }
  Save "5-dragging"
  $during = [Desk]::Stickers().Count
  [Desk]::Button($false)
  $back = Wait-For 4 { [Desk]::Stickers().Count -eq 3 }
  Start-Sleep 1
  Save "6-dropped"
  $now = [Desk]::Stickers()
  $far = @($now | Where-Object { [math]::Abs($_.X + 24 - $tx) -lt 90 -and [math]::Abs($_.Y + 24 - $ty) -lt 90 })
  Check "the dragged sticker hides while it moves" ($during -eq 2)
  Check "it comes back where it was dropped" ($back -and $far.Count -eq 1)
  if ($far.Count -eq 1) { Check "and moves there" ((Moves $far[0]) -gt 0.5) }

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

# Undo, and take it all off again
foreach ($f in $folders) { Start-Process $app -ArgumentList "undo", "`"$f`"" -Wait -WindowStyle Hidden }
Check "undo leaves nothing behind" (@($folders | Where-Object { Get-ChildItem -Force $_ }).Count -eq 0)
Check "the player stops by itself when nothing is left" ($player.WaitForExit(5000))
Start-Sleep 1
Save "9-undone"

Start-Process (Join-Path $env:LOCALAPPDATA "Slapfold\uninstall.exe") "/S" -Wait
Check "it uninstalls" (Wait-For 15 { -not (Test-Path $app) })
Remove-Item -Recurse -Force $folders

Write-Host "`n--- player"
Get-Content $log -ErrorAction SilentlyContinue | Select-Object -First 60
if ($failed) { Write-Host "`n$($failed.Count) failed"; exit 1 }
