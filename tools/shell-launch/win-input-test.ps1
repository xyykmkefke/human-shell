# shell-launch Windows 输入自动化（PowerShell + user32 SendInput/mouse_event）
# 用法：
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\shell-launch\win-input-test.ps1 [-Exe PATH] [-Port 8789]
# 验证：点击输入框 → IME control/cursor area；拖选文本 + Ctrl+C/V（剪贴板）；右键菜单 + Esc；
#       Ctrl+L 地址栏（Windows 下键入经 Ime::Commit 进入地址栏）→ Enter 提交 → 链接/历史后退；
#       embedder controls（<select> / color / file / alert·confirm·prompt / img alt tooltip）；
#       书签（Ctrl+D、Ctrl+B）/ 历史面板（Ctrl+H）/ 标签页（Ctrl+T、Ctrl+Tab、Ctrl+Shift+Tab、Ctrl+W）；
#       Ctrl+Q 退出。
# 确定性加固：窗口置顶并固定几何；每个输入步骤前 EnsureFocus 校验前台窗口（不是被测窗口就拉回前台，仍失败则 ABORT 退出 2，
#       绝不把按键/鼠标事件发给别的窗口）；地址栏键入前切 en-US 布局并解除 IME 关联；结束时对日志断言，缺失关键步骤返回 1。
#       运行期间请保持桌面可交互（不要切走窗口/锁屏）。
param(
    [string]$Exe = 'D:\capy-build\servo-target\debug\shell-launch.exe',
    [int]$Port = 8789
)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Native {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);
  [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
  [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
  [DllImport("user32.dll")] public static extern short VkKeyScan(char ch);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("imm32.dll")] public static extern IntPtr ImmAssociateContext(IntPtr hWnd, IntPtr hIMC);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadKeyboardLayout(string pwszKLID, uint Flags);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
  public struct POINT { public int X; public int Y; }
  public struct RECT { public int L; public int T; public int R; public int B; }
  public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder sb, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, System.Text.StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
  // 找到被测进程真正的主窗口：跳过 winit 的隐藏事件目标窗口（class "Winit Thread Event Target"，15x15）
  public static IntPtr FindAppWindow(int pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint wpid;
      GetWindowThreadProcessId(h, out wpid);
      if (wpid != (uint)pid) return true;
      if (!IsWindowVisible(h)) return true;
      RECT r;
      GetWindowRect(h, out r);
      if (r.R - r.L < 200 || r.B - r.T < 150) return true;
      var sb = new System.Text.StringBuilder(256);
      GetClassName(h, sb, 256);
      if (sb.ToString().IndexOf("Event Target", StringComparison.OrdinalIgnoreCase) >= 0) return true;
      found = h;
      return false;
    }, IntPtr.Zero);
    return found;
  }
}
"@
[Native]::SetProcessDPIAware() | Out-Null

$pageDir = Join-Path $PSScriptRoot 'win-input-page'
$logDir = Join-Path $env:TEMP 'shell-launch-win-input'
New-Item -ItemType Directory -Force $logDir | Out-Null
$out = Join-Path $logDir 'win-input.log'
$err = Join-Path $logDir 'win-input.err'
Remove-Item -ErrorAction SilentlyContinue $out, $err

$uploadFile = 'C:\tmp\win-upload.txt'
Set-Content -Path $uploadFile -Value 'upload body' -Encoding ASCII

Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -match 'http\.server' -and $_.CommandLine -match "$Port" } | ForEach-Object { try { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } catch {} }
$http = Start-Process -FilePath 'python' -ArgumentList @('-m','http.server',"$Port",'--bind','127.0.0.1','--directory',"`"$pageDir`"") -WindowStyle Hidden -PassThru
Start-Sleep -Milliseconds 800

$url = "http://127.0.0.1:$Port/index.html"
$p = Start-Process -FilePath $Exe -ArgumentList @("`"$url`"") -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
$h = [IntPtr]::Zero
for ($i = 0; $i -lt 150; $i++) {
  $h = [Native]::FindAppWindow($p.Id)
  if ($h -ne [IntPtr]::Zero) { break }
  Start-Sleep -Milliseconds 100
}
if ($h -eq [IntPtr]::Zero) { Write-Output 'NO_WINDOW'; try { $p.Kill() } catch {}; try { $http.Kill() } catch {}; exit 1 }
function AbortRun([string]$why) {
  $fg = [Native]::GetForegroundWindow()
  $sb = New-Object System.Text.StringBuilder 256
  [void][Native]::GetClassName($fg, $sb, 256)
  $tb = New-Object System.Text.StringBuilder 256
  [void][Native]::GetWindowText($fg, $tb, 256)
  $p.Refresh()
  Write-Output ("ABORT " + $why + " fg_class=[" + $sb.ToString() + "] fg_title=[" + $tb.ToString() + "] app_exited=" + $p.HasExited)
  try { $p.Kill() } catch {}
  try { $http.Kill() } catch {}
  exit 2
}

function FocusWindow([IntPtr]$w) {
  [Native]::ShowWindow($w, 5) | Out-Null
  [Native]::BringWindowToTop($w) | Out-Null
  $fg = [Native]::GetForegroundWindow()
  $procId = [uint32]0
  $tidFg = [Native]::GetWindowThreadProcessId($fg, [ref]$procId)
  $tidMe = [Native]::GetCurrentThreadId()
  if ($tidFg -ne 0) { [Native]::AttachThreadInput($tidMe, $tidFg, $true) | Out-Null }
  [Native]::SetForegroundWindow($w) | Out-Null
  if ($tidFg -ne 0) { [Native]::AttachThreadInput($tidMe, $tidFg, $false) | Out-Null }
  # 置顶，避免被其他窗口遮挡（后台进程的 SetForegroundWindow 受前台锁限制）
  [Native]::SetWindowPos($w, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
  Start-Sleep -Milliseconds 120
  return ([Native]::GetForegroundWindow() -eq $w)
}

# 每个输入步骤前调用：确认前台窗口就是被测窗口，否则尝试拉回前台；仍失败则中止，绝不把输入发给别的窗口
function EnsureFocus([string]$step) {
  if ([Native]::GetForegroundWindow() -eq $h) { return }
  for ($i = 0; $i -lt 5; $i++) {
    if (FocusWindow $h) { return }
    Start-Sleep -Milliseconds 200
  }
  AbortRun ("focus lost at step: " + $step)
}

$script:enHkl = [Native]::LoadKeyboardLayout('00000409', 1)
function UseEnglishLayout([IntPtr]$w) {
  # 切到 en-US 键盘布局：overlay 关闭 / 地址栏打开时 Servo 会 set_ime_allowed(true) 重新关联系统输入法，
  # 中文拼音会把地址栏里的 ASCII 组合成中文（如 "red.html" → "热点。html"）
  [Native]::PostMessage($w, 0x0050, [IntPtr]::Zero, $script:enHkl) | Out-Null
  Start-Sleep -Milliseconds 150
}

# 固定窗口位置/尺寸（物理像素 800x600，与 ui scale=1.5 下的画布一致），避免窗口被摆到屏幕边缘/被遮挡时拖选误抓边框
[Native]::SetWindowPos($h, [IntPtr](-1), 40, 40, 800, 600, 0x0040) | Out-Null
if (-not (FocusWindow $h)) { AbortRun 'cannot bring window to foreground at start' }
Start-Sleep -Milliseconds 1600

function MoveTo([IntPtr]$w, [int]$cx, [int]$cy) {
  $pt = New-Object Native+POINT
  $pt.X = $cx; $pt.Y = $cy
  [Native]::ClientToScreen($w, [ref]$pt) | Out-Null
  [Native]::SetCursorPos($pt.X, $pt.Y) | Out-Null
  Start-Sleep -Milliseconds 70
}
function ClickAt([IntPtr]$w, [int]$cx, [int]$cy, [switch]$Right) {
  MoveTo $w $cx $cy
  if ($Right) {
    [Native]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Native]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
  } else {
    [Native]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Native]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  }
  Start-Sleep -Milliseconds 100
}
function KeyDown([byte]$vk) { [Native]::keybd_event($vk, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 25 }
function KeyUp([byte]$vk) { [Native]::keybd_event($vk, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 25 }
function PressVk([byte]$vk) { KeyDown $vk; KeyUp $vk }
function Combo([byte]$mod, [byte]$vk) { KeyDown $mod; PressVk $vk; KeyUp $mod; Start-Sleep -Milliseconds 70 }
function Combo2([byte]$mod1, [byte]$mod2, [byte]$vk) { KeyDown $mod1; KeyDown $mod2; PressVk $vk; KeyUp $mod2; KeyUp $mod1; Start-Sleep -Milliseconds 70 }
function TypeAscii([string]$s) {
  foreach ($ch in $s.ToCharArray()) {
    $r = [Native]::VkKeyScan($ch)
    if ($r -eq -1) { continue }
    $vk = [byte]($r -band 0xFF)
    $shift = (($r -shr 8) -band 1) -ne 0
    if ($shift) { KeyDown 0x10 }
    PressVk $vk
    if ($shift) { KeyUp 0x10 }
    Start-Sleep -Milliseconds 30
  }
}

Write-Output 'STEP drag-select'
EnsureFocus 'drag-select'
MoveTo $h 30 115
[Native]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 150
foreach ($x in 60, 100, 150, 200, 260, 300) { MoveTo $h $x 115 }
Start-Sleep -Milliseconds 150
[Native]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 500
Write-Output 'STEP ctrl+c'
EnsureFocus 'ctrl+c'
Combo 0x11 0x43
Start-Sleep -Milliseconds 500
Write-Output 'STEP click input + ctrl+v'
EnsureFocus 'click input + ctrl+v'
ClickAt $h 100 55
Start-Sleep -Milliseconds 500
Combo 0x11 0x56
Start-Sleep -Milliseconds 700
Write-Output 'STEP right-click menu + escape'
EnsureFocus 'right-click menu + escape'
ClickAt $h 400 300 -Right
Start-Sleep -Milliseconds 800
PressVk 0x1B
Start-Sleep -Milliseconds 600
Write-Output 'STEP ctrl+l + type url + enter x2'
EnsureFocus 'ctrl+l + type url + enter x2'
Combo 0x11 0x4C
Start-Sleep -Milliseconds 300
UseEnglishLayout $h
TypeAscii "http://127.0.0.1:$Port/red.html"
Start-Sleep -Milliseconds 300
PressVk 0x0D
Start-Sleep -Milliseconds 400
PressVk 0x0D
Start-Sleep -Milliseconds 1500
Write-Output 'STEP alt+left'
EnsureFocus 'alt+left'
Combo 0x12 0x25
Start-Sleep -Milliseconds 1200

# 之后的步骤用原始按键事件（解除窗口与系统中文输入法的关联），避免拼音输入法把键入的字母组合成中文
Write-Output 'STEP detach ime'
EnsureFocus 'detach ime'
[Native]::ImmAssociateContext($h, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 300

Write-Output 'STEP select popup (Down + Enter)'
EnsureFocus 'select popup'
ClickAt $h 50 245
Start-Sleep -Milliseconds 700
PressVk 0x28
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP color picker (Right + Enter) + probe'
EnsureFocus 'color picker'
ClickAt $h 44 282
Start-Sleep -Milliseconds 700
PressVk 0x27
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 600
ClickAt $h 70 392
Start-Sleep -Milliseconds 700
Write-Output 'STEP file picker (type path + Enter)'
EnsureFocus 'file picker'
ClickAt $h 60 312
Start-Sleep -Milliseconds 700
TypeAscii "C:/tmp/win-upload.txt"
Start-Sleep -Milliseconds 300
PressVk 0x0D
Start-Sleep -Milliseconds 900
Write-Output 'STEP alert (Enter)'
EnsureFocus 'alert'
ClickAt $h 55 353
Start-Sleep -Milliseconds 700
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP confirm (Esc then Enter)'
EnsureFocus 'confirm'
ClickAt $h 135 353
Start-Sleep -Milliseconds 700
PressVk 0x1B
Start-Sleep -Milliseconds 700
ClickAt $h 135 353
Start-Sleep -Milliseconds 700
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP prompt (type z + Enter)'
EnsureFocus 'prompt'
ClickAt $h 215 353
Start-Sleep -Milliseconds 700
TypeAscii 'z'
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP tooltip hover'
EnsureFocus 'tooltip hover'
MoveTo $h 300 353
Start-Sleep -Milliseconds 1500
MoveTo $h 500 420
Start-Sleep -Milliseconds 600

Write-Output 'STEP reload + bookmark index'
EnsureFocus 'reload + bookmark index'
Combo 0x11 0x52
Start-Sleep -Milliseconds 1000
Combo 0x11 0x44
Start-Sleep -Milliseconds 500
Write-Output 'STEP navigate red + bookmark + bookmarks panel Enter'
EnsureFocus 'navigate red + bookmark'
Combo 0x11 0x4C
Start-Sleep -Milliseconds 300
[Native]::ImmAssociateContext($h, [IntPtr]::Zero) | Out-Null
UseEnglishLayout $h
TypeAscii "127.0.0.1:$Port/red.html"
Start-Sleep -Milliseconds 300
PressVk 0x0D
Start-Sleep -Milliseconds 1400
Combo 0x11 0x44
Start-Sleep -Milliseconds 500
Combo 0x11 0x42
Start-Sleep -Milliseconds 600
PressVk 0x0D
Start-Sleep -Milliseconds 1500
Write-Output 'STEP history panel (Ctrl+H, Down, Enter)'
EnsureFocus 'history panel'
Combo 0x11 0x48
Start-Sleep -Milliseconds 600
PressVk 0x28
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 1500
Write-Output 'STEP tabs (Ctrl+T, navigate blue, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+W)'
EnsureFocus 'tabs'
Combo 0x11 0x54
Start-Sleep -Milliseconds 1000
Combo 0x11 0x4C
Start-Sleep -Milliseconds 300
[Native]::ImmAssociateContext($h, [IntPtr]::Zero) | Out-Null
UseEnglishLayout $h
TypeAscii "127.0.0.1:$Port/blue.html"
Start-Sleep -Milliseconds 300
PressVk 0x0D
Start-Sleep -Milliseconds 1500
Combo 0x11 0x09
Start-Sleep -Milliseconds 1500
Combo2 0x11 0x10 0x09
Start-Sleep -Milliseconds 1500
Combo 0x11 0x57
Start-Sleep -Milliseconds 1500

Write-Output 'STEP ctrl+q'
EnsureFocus 'ctrl+q'
Combo 0x11 0x51
if (-not $p.WaitForExit(8000)) { try { $p.Kill() } catch {}; Write-Output 'KILLED_TIMEOUT' } else { Write-Output ("EXIT=" + $p.ExitCode) }
try { $http.Kill() } catch {}
Get-Content -Path $out | Select-String -Pattern 'ime control|ime cursor|clipboard |context menu|page title=|page url=|address |history |bookmark|select |select submit|color picker|file picker|dialog |tooltip |tab |frames=' | Select-Object -Last 70

# 断言：关键步骤必须出现在日志里，否则返回非零（避免"看起来跑完"但实际按键丢失）
$logText = (Get-Content -Path $out -Raw)
if ($null -eq $logText) { $logText = '' }
$expect = @(
  @('ime control pane=', 'ime control'),
  @('ime cursor area', 'ime cursor'),
  @('clipboard set text_len=[1-9]', 'clipboard set'),
  @('clipboard get text_len=[1-9]', 'clipboard get'),
  @('context menu open pane=', 'context menu open'),
  @('page title="Red Page"', 'navigate red'),
  @('address submit raw=', 'address submit'),
  @('select submit pane=', 'select submit'),
  @('color picker submit pane=', 'color picker submit'),
  @('file picker submit pane=', 'file picker submit'),
  @('dialog open pane=1 kind=Alert', 'alert dialog'),
  @('dialog open pane=1 kind=Confirm', 'confirm dialog'),
  @('dialog open pane=1 kind=Prompt', 'prompt dialog'),
  @('tooltip show pane=1', 'tooltip show'),
  @('bookmarks open entries=', 'bookmarks open'),
  @('history open entries=', 'history open'),
  @('tab new index=2/2', 'tab new'),
  @('tab switch index=', 'tab switch'),
  @('tab closed title=', 'tab closed'),
  @('page title="Blue Page"', 'navigate blue')
)
$failed = @()
foreach ($e in $expect) {
  if ($logText -notmatch $e[0]) { $failed += $e[1] }
}
if ($failed.Count -gt 0) {
  Write-Output ("ASSERT_FAIL missing: " + ($failed -join ', '))
  exit 1
}
Write-Output ("ASSERT_OK checks=" + $expect.Count)
exit 0
