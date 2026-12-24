# Drives the app by posting messages to its own window: the user's mouse and keyboard stay free.
# Usage: ui.ps1 "start C:\full\path.png" "click 40 57" "shot name" ... ; coordinates are client pixels.
$Repo = Split-Path $PSScriptRoot
# window titles are matched below, so the app speaks English unless a language is asked for
if (-not $env:IMAGEVIEWPLUS_LANG) { $env:IMAGEVIEWPLUS_LANG = 'en' }
$U = "$Repo\target\ui"
New-Item -ItemType Directory -Force "$U\shots", "$U\appdata\ImageViewPlus" | Out-Null
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Ri, B; }
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint c, uint t);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h, EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] public static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, string l);
  public static List<IntPtr> Under(IntPtr h) {
    var l = new List<IntPtr>(); EnumChildWindows(h, (c, p) => { l.Add(c); return true; }, IntPtr.Zero); return l;
  }
  public static List<IntPtr> Of(uint pid) {
    var l = new List<IntPtr>();
    EnumWindows((h, p) => { uint id; GetWindowThreadProcessId(h, out id); if (id == pid && IsWindowVisible(h)) l.Add(h); return true; }, IntPtr.Zero);
    return l;
  }
}
"@
[W]::SetProcessDPIAware() | Out-Null
$pidFile = "$U\pid.txt"
function Get-Main {
  $id = [uint32](Get-Content $pidFile)
  foreach ($h in [W]::Of($id)) {
    $s = New-Object Text.StringBuilder 256
    [W]::GetClassName($h, $s, 256) | Out-Null
    if ("$s" -notlike "GpuiFast::Window") { continue }
    $t = New-Object Text.StringBuilder 256
    [W]::GetWindowText($h, $t, 256) | Out-Null
    if (("$t" -like "*projector*") -eq $script:onProjector) { return $h }
  }
  throw "no app window"
}
function Get-Kind($class) {
  # the largest of that class: a tooltip can be open beside a menu
  $best = $null; $area = 0
  foreach ($h in [W]::Of([uint32](Get-Content $pidFile))) {
    $s = New-Object Text.StringBuilder 256; [W]::GetClassName($h, $s, 256) | Out-Null
    if ("$s" -ne $class) { continue }
    $r = New-Object W+R; [W]::GetWindowRect($h, [ref]$r) | Out-Null
    $a = ($r.Ri - $r.L) * ($r.B - $r.T)
    if ($a -gt $area) { $best = $h; $area = $a }
  }
  if (-not $best) { throw "no $class window" }
  $best
}
function Send-Msg($m, $w, $l) { [W]::PostMessage((Get-Main), $m, [IntPtr]$w, [IntPtr]$l) | Out-Null; Start-Sleep -Milliseconds 60 }
function Get-Pos($x, $y) { ([int]$y -shl 16) -bor ([int]$x -band 0xFFFF) }
function Save-Shot($h, $name, $flags) {
  $r = New-Object W+R
  if ($flags -band 1) { [W]::GetClientRect($h, [ref]$r) | Out-Null } else { [W]::GetWindowRect($h, [ref]$r) | Out-Null }
  $bmp = New-Object System.Drawing.Bitmap(($r.Ri - $r.L), ($r.B - $r.T))
  $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [W]::PrintWindow($h, $dc, $flags) | Out-Null
  $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save("$U\shots\$name.png")
  "$name $($bmp.Width)x$($bmp.Height)"; $bmp.Dispose()
}
$script:onProjector = $false
foreach ($action in $args) {
  $a = $action -split ' '
  switch ($a[0]) {
    'start' {
      $old = $env:APPDATA; $env:APPDATA = "$U\appdata"   # the child's config goes here, not the user's
      $p = Start-Process "$Repo\target\release\imageviewplus.exe" -ArgumentList "`"$($action.Substring(6))`"" -PassThru
      $env:APPDATA = $old; Set-Content $pidFile $p.Id; Start-Sleep -Seconds 3
    }
    'on' { $script:onProjector = $a[1] -eq 'projector' }   # which window the next actions go to
    'move' { Send-Msg 0x200 0 (Get-Pos $a[1] $a[2]) }
    'click' {
      Send-Msg 0x200 0 (Get-Pos $a[1] $a[2]); Send-Msg 0x201 1 (Get-Pos $a[1] $a[2]); Send-Msg 0x202 0 (Get-Pos $a[1] $a[2])
      Start-Sleep -Milliseconds 600
    }
    'drag' {
      Send-Msg 0x200 0 (Get-Pos $a[1] $a[2]); Send-Msg 0x201 1 (Get-Pos $a[1] $a[2])
      foreach ($i in 1..6) { Send-Msg 0x200 1 (Get-Pos ([int]$a[1] + ([int]$a[3] - [int]$a[1]) * $i / 6) ([int]$a[2] + ([int]$a[4] - [int]$a[2]) * $i / 6)) }
      Send-Msg 0x202 0 (Get-Pos $a[3] $a[4]); Start-Sleep -Milliseconds 600
    }
    # a drag in steps, to look at it while the button is held
    'down' { Send-Msg 0x200 0 (Get-Pos $a[1] $a[2]); Send-Msg 0x201 1 (Get-Pos $a[1] $a[2]) }
    'to' { Send-Msg 0x200 1 (Get-Pos $a[1] $a[2]) }
    'up' { Send-Msg 0x202 0 (Get-Pos $a[1] $a[2]); Start-Sleep -Milliseconds 600 }
    'wheel' {
      # WM_MOUSEWHEEL takes screen coordinates
      $h = Get-Main; $r = New-Object W+R; [W]::GetWindowRect($h, [ref]$r) | Out-Null
      Send-Msg 0x20A ([int64]([int]$a[3] * 120) -shl 16) (Get-Pos ($r.L + [int]$a[1] + 9) ($r.T + [int]$a[2]))
      Start-Sleep -Milliseconds 400
    }
    'key' {
      $vk = [Convert]::ToInt32($a[1], 16); $sc = [W]::MapVirtualKey($vk, 0)
      $ext = 0; if (@(0x21,0x22,0x23,0x24,0x25,0x26,0x27,0x28,0x2E) -contains $vk) { $ext = 0x01000000 }
      Send-Msg 0x100 $vk (1 -bor ($sc -shl 16) -bor $ext)
      Send-Msg 0x101 $vk ([int64](0xC0000001L -bor ($sc -shl 16) -bor $ext))
      Start-Sleep -Milliseconds 400
    }
    'size' { [W]::SetWindowPos((Get-Main), [IntPtr]::Zero, 20, 20, [int]$a[1], [int]$a[2], 0x14) | Out-Null; Start-Sleep -Milliseconds 900 }
    'wait' { Start-Sleep -Milliseconds ([int]$a[1]) }
    'shot' { Save-Shot (Get-Main) $a[1] 3 }
    'wins' {
      foreach ($h in [W]::Of([uint32](Get-Content $pidFile))) {
        $c = New-Object Text.StringBuilder 256; $t = New-Object Text.StringBuilder 256
        [W]::GetClassName($h, $c, 256) | Out-Null; [W]::GetWindowText($h, $t, 256) | Out-Null
        "$h [$c] $t"
      }
    }
    'pshot' { Save-Shot (Get-Kind 'GpuiFast::Popup') $a[1] 2 }
    { $_ -in 'pclick','iclick' } {
      $h = Get-Kind $(if ($a[0] -eq 'pclick') { 'GpuiFast::Popup' } else { 'GpuiFast::PopupInput' })
      foreach ($m in @(@(0x200,0), @(0x201,1), @(0x202,0))) { [W]::PostMessage($h, $m[0], [IntPtr]$m[1], [IntPtr](Get-Pos $a[1] $a[2])) | Out-Null; Start-Sleep -Milliseconds 100 }
      Start-Sleep -Milliseconds 700
    }
    'dialog' {
      # the native open/save dialog: put the path in its file name box and confirm
      $d = Get-Kind '#32770'
      $class = { param($h) $c = New-Object Text.StringBuilder 256; [W]::GetClassName($h, $c, 256) | Out-Null; "$c" }
      $edit = [W]::Under($d) | Where-Object { (& $class $_) -eq 'Edit' -and (& $class ([W]::GetParent($_))) -like 'ComboBox*' } | Select-Object -First 1
      if (-not $edit) { throw "no file name box" }
      [W]::SendText($edit, 0x0C, [IntPtr]::Zero, $action.Substring(7)) | Out-Null; Start-Sleep -Milliseconds 300
      [W]::PostMessage($d, 0x111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 2000
    }
    'close' { Send-Msg 0x10 0 0; Start-Sleep -Milliseconds 1500 }   # WM_CLOSE, as the title bar's X does
    'stop' { Stop-Process -Id ([int](Get-Content $pidFile)) -Confirm:$false }
  }
}

