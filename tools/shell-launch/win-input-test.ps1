# shell-launch Windows 输入自动化（PowerShell + user32 SendInput/mouse_event）
# 用法：
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\shell-launch\win-input-test.ps1 [-Exe PATH] [-Port 8789]
# 验证：点击输入框 → IME control/cursor area；拖选文本 + Ctrl+C/V（剪贴板）；右键菜单 + Esc；
#       Ctrl+L 地址栏（Windows 下键入经 Ime::Commit 进入地址栏）→ Enter 提交 → 链接/历史后退；
#       embedder controls（<select> / color / file / alert·confirm·prompt / img alt tooltip）；
#       书签（Ctrl+D、Ctrl+B）/ 历史面板（Ctrl+H）/ 标签页（Ctrl+T、Ctrl+Tab、Ctrl+Shift+Tab、Ctrl+W）；
#       Ctrl+Q 退出。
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
  public struct POINT { public int X; public int Y; }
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
  $p.Refresh()
  if ($p.MainWindowHandle -ne [IntPtr]::Zero) { $h = $p.MainWindowHandle; break }
  Start-Sleep -Milliseconds 100
}
if ($h -eq [IntPtr]::Zero) { Write-Output 'NO_WINDOW'; try { $p.Kill() } catch {}; try { $http.Kill() } catch {}; exit 1 }
[Native]::ShowWindow($h, 5) | Out-Null
[Native]::SetForegroundWindow($h) | Out-Null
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
MoveTo $h 30 115
[Native]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 150
foreach ($x in 60, 100, 150, 200, 260, 300) { MoveTo $h $x 115 }
Start-Sleep -Milliseconds 150
[Native]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 500
Write-Output 'STEP ctrl+c'
Combo 0x11 0x43
Start-Sleep -Milliseconds 500
Write-Output 'STEP click input + ctrl+v'
ClickAt $h 100 55
Start-Sleep -Milliseconds 500
Combo 0x11 0x56
Start-Sleep -Milliseconds 700
Write-Output 'STEP right-click menu + escape'
ClickAt $h 400 300 -Right
Start-Sleep -Milliseconds 800
PressVk 0x1B
Start-Sleep -Milliseconds 600
Write-Output 'STEP ctrl+l + type url + enter x2'
Combo 0x11 0x4C
Start-Sleep -Milliseconds 300
TypeAscii "http://127.0.0.1:$Port/red.html"
Start-Sleep -Milliseconds 300
PressVk 0x0D
Start-Sleep -Milliseconds 400
PressVk 0x0D
Start-Sleep -Milliseconds 1500
Write-Output 'STEP alt+left'
Combo 0x12 0x25
Start-Sleep -Milliseconds 1200

# 之后的步骤用原始按键事件（解除窗口与系统中文输入法的关联），避免拼音输入法把键入的字母组合成中文
Write-Output 'STEP detach ime'
[Native]::ImmAssociateContext($h, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 300

Write-Output 'STEP select popup (Down + Enter)'
ClickAt $h 50 245
Start-Sleep -Milliseconds 700
PressVk 0x28
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP color picker (Right + Enter) + probe'
ClickAt $h 44 282
Start-Sleep -Milliseconds 700
PressVk 0x27
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 600
ClickAt $h 70 392
Start-Sleep -Milliseconds 700
Write-Output 'STEP file picker (type path + Enter)'
ClickAt $h 60 312
Start-Sleep -Milliseconds 700
TypeAscii "C:/tmp/win-upload.txt"
Start-Sleep -Milliseconds 300
PressVk 0x0D
Start-Sleep -Milliseconds 900
Write-Output 'STEP alert (Enter)'
ClickAt $h 55 353
Start-Sleep -Milliseconds 700
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP confirm (Esc then Enter)'
ClickAt $h 135 353
Start-Sleep -Milliseconds 700
PressVk 0x1B
Start-Sleep -Milliseconds 700
ClickAt $h 135 353
Start-Sleep -Milliseconds 700
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP prompt (type z + Enter)'
ClickAt $h 215 353
Start-Sleep -Milliseconds 700
TypeAscii 'z'
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 700
Write-Output 'STEP tooltip hover'
MoveTo $h 300 353
Start-Sleep -Milliseconds 1500
MoveTo $h 500 420
Start-Sleep -Milliseconds 600

Write-Output 'STEP reload + bookmark index'
Combo 0x11 0x52
Start-Sleep -Milliseconds 1000
Combo 0x11 0x44
Start-Sleep -Milliseconds 500
Write-Output 'STEP navigate red + bookmark + bookmarks panel Enter'
Combo 0x11 0x4C
Start-Sleep -Milliseconds 300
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
Combo 0x11 0x48
Start-Sleep -Milliseconds 600
PressVk 0x28
Start-Sleep -Milliseconds 200
PressVk 0x0D
Start-Sleep -Milliseconds 1500
Write-Output 'STEP tabs (Ctrl+T, navigate blue, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+W)'
Combo 0x11 0x54
Start-Sleep -Milliseconds 1000
Combo 0x11 0x4C
Start-Sleep -Milliseconds 300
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
Combo 0x11 0x51
if (-not $p.WaitForExit(8000)) { try { $p.Kill() } catch {}; Write-Output 'KILLED_TIMEOUT' } else { Write-Output ("EXIT=" + $p.ExitCode) }
try { $http.Kill() } catch {}
Get-Content -Path $out | Select-String -Pattern 'ime control|ime cursor|clipboard |context menu|page title=|page url=|address |history |bookmark|select |select submit|color picker|file picker|dialog |tooltip |tab |frames=' | Select-Object -Last 70
