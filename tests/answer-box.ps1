# Waits for a message box of a process, prints what it says and answers it: 1 OK, 2 Cancel, 6 Yes, 7 No
param([int]$ProcessId, [int]$Answer, [int]$Wait = 15)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class Box {
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Each e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static IntPtr Find(uint pid) { IntPtr at = IntPtr.Zero; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); var s = new StringBuilder(64); GetClassName(h, s, 64); if (p == pid && s.ToString() == "#32770") { at = h; return false; } return true; }, IntPtr.Zero); return at; }
  public static string Says(IntPtr b) { var all = new StringBuilder(); EnumChildWindows(b, (h, l) => { var s = new StringBuilder(2000); GetWindowText(h, s, 2000); all.Append(s).Append(" | "); return true; }, IntPtr.Zero); return all.ToString(); }
}
'@
for ($i = 0; $i -lt $Wait * 10; $i++) {
  $b = [Box]::Find($ProcessId)
  if ($b -ne [IntPtr]::Zero) { Start-Sleep -Milliseconds 200; [Box]::Says($b); [void][Box]::PostMessage($b, 0x111, [IntPtr]$Answer, [IntPtr]::Zero); exit 0 }
  Start-Sleep -Milliseconds 100
}
'nothing'; exit 1
