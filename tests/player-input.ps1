# Sends the mouse and keyboard to the player window inside Hizou (and nowhere else).
#   -Do "move 300 200; click 300 200; key 0x4F; focus"
# "shot C:\x.png" saves a picture of Hizou's own window, video included, and needs no player.
# Without -Do it stays, and takes such lines one after the other until its input ends (drive.mjs uses it like that:
# starting PowerShell for each one took a second or two). Each answer ends with #, and one that went wrong begins with !.
param([int]$ProcessId, [string]$Do)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class P {
  public delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h, E e, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint k, uint t);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(uint t, ref G g);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public struct R { public int L, T, Rt, B; }
  public struct G { public int size, flags; public IntPtr active, focus, capture, menu, move, caret; public R rc; }
  public static string Name(IntPtr h) { var s = new StringBuilder(99); GetClassNameW(h, s, 99); return s.ToString(); }
  public static IntPtr Find(IntPtr top) { IntPtr f = IntPtr.Zero; EnumChildWindows(top, (h, l) => { if (Name(GetParent(h)) == "HizouStage") { f = h; return false; } return true; }, IntPtr.Zero); return f; }
  [DllImport("user32.dll")] public static extern bool EnumWindows(E e, IntPtr l);
  // (Windows' own "main window" can be one of Tauri's invisible helpers, once Hizou is in the taskbar.)
  public static IntPtr TopOf(int id) { IntPtr f = IntPtr.Zero; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p != id || Name(h) != "Tauri Window") return true; f = h; return false; }, IntPtr.Zero); return f; }
  [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  public static string Focus(IntPtr h) { uint p; var g = new G(); g.size = Marshal.SizeOf(typeof(G)); GetGUIThreadInfo(GetWindowThreadProcessId(h, out p), ref g); return Name(g.focus); }
}
'@
[void][P]::SetProcessDPIAware()
Add-Type -AssemblyName System.Drawing
function Shot($file) {
  $w = [P]::TopOf($ProcessId); $r = New-Object P+R; [void][P]::GetWindowRect($w, [ref]$r)
  $b = New-Object System.Drawing.Bitmap ($r.Rt - $r.L), ($r.B - $r.T); $g = [System.Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc()
  [void][P]::PrintWindow($w, $dc, 2); $g.ReleaseHdc($dc); $b.Save($file); $g.Dispose(); $b.Dispose()
}
function Act($Do) {
if ($Do -match '^shot (.+)$') { Shot $Matches[1]; return }
$top = [P]::TopOf($ProcessId)
# Out of the taskbar again. Once Hizou is locked there is no player window to look for.
if ($Do -eq 'restore') { [void][P]::ShowWindow($top, 9); [void][P]::SetForegroundWindow($top); return }
# After Hizou was locked the player is made anew, and its window comes a moment after the video.
for ($i = 0; $i -lt 50; $i++) { $h = [P]::Find($top); if ($h -ne [IntPtr]::Zero) { break }; Start-Sleep -Milliseconds 100; $top = [P]::TopOf($ProcessId) }
if ($h -eq [IntPtr]::Zero) { $seen = [Collections.Generic.List[string]]::new(); [void][P]::EnumChildWindows($top, { param($c, $l) $seen.Add([P]::Name($c) + '<' + [P]::Name([P]::GetParent($c))); $true }, [IntPtr]::Zero); throw "no player window; in $top $([P]::Name($top)): $($seen -join ', ')" }
foreach ($step in $Do -split ';') {
  $a = $step.Trim() -split ' '
  if ($a.Count -gt 2) { $at = [IntPtr](([int]$a[2] -shl 16) -bor [int]$a[1]) }
  switch ($a[0]) {
    'move' { [void][P]::PostMessageW($h, 0x200, [IntPtr]0, $at) }
    'click' { foreach ($m in @(0x200, 0), @(0x201, 1), @(0x202, 0)) { [void][P]::PostMessageW($h, $m[0], [IntPtr]$m[1], $at) } }
    'key' { $k = [uint32]$a[1]; $s = [P]::MapVirtualKeyW($k, 0) -shl 16; [void][P]::PostMessageW($h, 0x100, [IntPtr][int]$k, [IntPtr][int64]($s -bor 1)); [void][P]::PostMessageW($h, 0x101, [IntPtr][int]$k, [IntPtr][int64]($s -bor 0xC0000001L)) }
    'wait' { Start-Sleep -Milliseconds $a[1] }
    'focus' { [P]::Focus($h) }
    'enabled' { [P]::IsWindowEnabled($h) }
    'visible' { [P]::IsWindowVisible($h) }
    'size' { $r = New-Object P+R; [void][P]::GetClientRect($h, [ref]$r); "$($r.Rt) $($r.B)" }
  }
}
}
if ($Do) { try { Act $Do; exit 0 } catch { [Console]::Error.WriteLine("$_"); exit 1 } }
$until = (Get-Date).AddMinutes(10)
$in = New-Object IO.StreamReader ([Console]::OpenStandardInput()), ([Text.UTF8Encoding]::new($false)) # (the console's own reader turns Japanese folder names into something else)
while ((Get-Date) -lt $until -and $null -ne ($line = $in.ReadLine())) {
  try { $said = (@(Act $line) -join '|') } catch { $said = "!$_" }
  [Console]::Out.WriteLine(($said -replace '[\r\n]+', ' ') + '#'); [Console]::Out.Flush()
}
