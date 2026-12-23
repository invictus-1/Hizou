# Presses real keys and moves the real mouse, as Windows gets them from a keyboard. ONLY FOR A TEST PC: it takes the
# whole desktop. Places are in Hizou's window, from its inside's top left.
# F24 goes before a window comes to the front: Windows lets only who pressed a key last do that, and F24 does nothing.
#   -ProcessId 123 -Do "front; click 300 200; key ctrl+tab; focus; drag 200 18 500 18"
# Without -Do it stays, and takes such lines one after the other until its input ends (or five minutes have gone by).
param([int]$ProcessId, [string]$Do)
if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'Only in a test PC.'; exit 3 }
Add-Type @'
using System; using System.Text; using System.Threading; using System.Runtime.InteropServices;
public static class K {
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint k, uint t);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(uint t, ref G g);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h, E e, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  static string Name(IntPtr h) { var s = new StringBuilder(99); GetClassNameW(h, s, 99); return s.ToString(); }
  public static IntPtr Stage(IntPtr top) { IntPtr f = IntPtr.Zero; EnumChildWindows(top, (h, l) => { if (Name(h) == "HizouStage") { f = h; return false; } return true; }, IntPtr.Zero); return f; }
  public struct P { public int X, Y; }
  public struct R { public int L, T, Rt, B; }
  public struct G { public int size, flags; public IntPtr active, focus, capture, menu, move, caret; public R rc; }
  public static string Focus() { var g = new G(); g.size = Marshal.SizeOf(typeof(G)); GetGUIThreadInfo(0, ref g); var s = new StringBuilder(99); GetClassNameW(g.focus, s, 99); return s.ToString(); }
  public static void Key(byte k, bool up) { bool ext = k >= 0x21 && k <= 0x2E; keybd_event(k, (byte)MapVirtualKeyW(k, 0), (uint)((up ? 2 : 0) | (ext ? 1 : 0)), UIntPtr.Zero); }
}
'@
[void][K]::SetProcessDPIAware()
$h = (Get-Process -Id $ProcessId).MainWindowHandle
$keys = @{ ctrl = 0x11; shift = 0x10; alt = 0x12; tab = 0x09; left = 0x25; right = 0x27; esc = 0x1B; pgup = 0x21; pgdn = 0x22; f10 = 0x79 }
function Put($x, $y) { $p = New-Object K+P; $p.X = $x; $p.Y = $y; [void][K]::ClientToScreen($h, [ref]$p); [void][K]::SetCursorPos($p.X, $p.Y); Start-Sleep -m 30; [K]::mouse_event(1, 1, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 30; [K]::mouse_event(1, -1, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 60 }
$other = $null; $until = (Get-Date).AddMinutes(5)
function Act($line) { foreach ($step in $line -split ';') {
  $a = $step.Trim() -split ' '
  switch ($a[0]) {
    'front' { [K]::Key(0x87, $false); [void][K]::SetForegroundWindow($h); [K]::Key(0x87, $true); Start-Sleep -m 250 }
    # Another window comes to the front, in the corner of the screen.
    'away' {
      if (-not $other) { $script:other = Start-Process charmap -PassThru; for ($i = 0; $i -lt 60 -and -not $other.MainWindowHandle; $i++) { Start-Sleep -m 100; $other.Refresh() } }
      $o = $other.MainWindowHandle; [void][K]::SetWindowPos($o, [IntPtr]::Zero, [K]::GetSystemMetrics(0) - 260, [K]::GetSystemMetrics(1) - 260, 0, 0, 1)
      [K]::Key(0x87, $false); [void][K]::SetForegroundWindow($o); [K]::Key(0x87, $true); Start-Sleep -m 300; "away $([K]::GetForegroundWindow() -eq $o)"
    }
    'visible' { $s = [K]::Stage($h); $s -ne [IntPtr]::Zero -and [K]::IsWindowVisible($s) }
    'size' { $r = New-Object K+R; [void][K]::GetClientRect($h, [ref]$r); "$($r.Rt) $($r.B)" }
    'key' {
      $all = $a[1] -split '\+' | ForEach-Object { if ($keys[$_]) { [byte]$keys[$_] } else { [byte][char]$_.ToUpper() } }
      foreach ($k in $all) { [K]::Key($k, $false); Start-Sleep -m 25 }
      [Array]::Reverse($all)
      foreach ($k in $all) { [K]::Key($k, $true); Start-Sleep -m 15 }
    }
    'down' { [K]::Key([byte]$keys[$a[1]], $false); Start-Sleep -m 20 }
    'up' { [K]::Key([byte]$keys[$a[1]], $true); Start-Sleep -m 20 }
    'move' { Put ([int]$a[1]) ([int]$a[2]) }
    'click' { Put ([int]$a[1]) ([int]$a[2]); [K]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 50; [K]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 50 }
    'drag' {
      Put ([int]$a[1]) ([int]$a[2]); [K]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 120
      for ($i = 1; $i -le 12; $i++) { $p = New-Object K+P; $p.X = [int]$a[1] + ([int]$a[3] - [int]$a[1]) * $i / 12; $p.Y = [int]$a[2] + ([int]$a[4] - [int]$a[2]) * $i / 12; [void][K]::ClientToScreen($h, [ref]$p); [void][K]::SetCursorPos($p.X, $p.Y); Start-Sleep -m 25 }
      Start-Sleep -m 250; <# (a slow PC draws the last bit of the way a moment later, and a hand rests there too) #> [K]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 60
    }
    'wheel' { Put ([int]$a[1]) ([int]$a[2]); [K]::mouse_event(0x800, 0, 0, [int]$a[3], [UIntPtr]::Zero); Start-Sleep -m 60 }
    'wait' { Start-Sleep -m ([int]$a[1]) }
    'focus' { "$([K]::Focus()) $([K]::GetForegroundWindow() -eq $h)" }
  }
} }
if ($Do) { Act $Do; exit }
'ready'
while ((Get-Date) -lt $until -and $null -ne ($line = [Console]::In.ReadLine())) { (@(Act $line) -join '|') + '#'; [Console]::Out.Flush() }
if ($other) { Stop-Process -Id $other.Id -ErrorAction SilentlyContinue }
