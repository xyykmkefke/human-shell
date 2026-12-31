# shell-launch Windows 原生构建脚本（x86_64-pc-windows-msvc）
# 用法：
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\shell-launch\build-windows.ps1 `
#     [-ForkPath D:\capy-build\g0-fork\servo] `
#     [-MozjsArchive D:\capy-build\mozjs-archive\libmozjs-x86_64-pc-windows-msvc.tar.gz] `
#     [-TargetDir D:\capy-build\servo-target] `
#     [-Jobs 2] [-Log C:\tmp\shell-launch-win.log]
# 说明：
#   - ForkPath 为 servo v0.9.0 + servo-core fork 补丁链的源码目录（见 servo-core/fork/README.md「Windows 侧重建记录」）。
#   - MozjsArchive 为预编译 Spidermonkey 包（gh release download mozjs-sys-v153.8.0-0 -R servo/mozjs -p libmozjs-x86_64-pc-windows-msvc.tar.gz）；
#     不指定时 mozjs_sys 会尝试内置 curl 下载并在受限 DNS 下回退源码构建（Windows 下 target 目录名不是 target 会 panic）。
#   - 源码副本目录应避开中文路径（可在 D:\capy-build\hs-win 上构建），脚本在当前目录构建。
param(
    [string]$ForkPath = 'D:\capy-build\g0-fork\servo',
    [string]$MozjsArchive = 'D:\capy-build\mozjs-archive\libmozjs-x86_64-pc-windows-msvc.tar.gz',
    [string]$TargetDir = 'D:\capy-build\servo-target',
    [int]$Jobs = 2,
    [string]$Log = 'C:\tmp\shell-launch-win.log'
)
$ErrorActionPreference = 'Stop'

$vc = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat'
if (-not (Test-Path $vc)) { Write-Output "vcvars64 not found: $vc"; exit 2 }
$envLines = & cmd.exe /c "`"$vc`" >nul && set"
foreach ($line in $envLines) {
    if ($line -match '^([^=]+)=(.*)$') {
        [Environment]::SetEnvironmentVariable($matches[1], $matches[2], 'Process')
    }
}
if (-not (Test-Path (Join-Path $ForkPath 'components\servo\Cargo.toml'))) { Write-Output "fork not found: $ForkPath"; exit 2 }
if (-not (Test-Path $MozjsArchive)) { Write-Output "mozjs archive not found: $MozjsArchive"; exit 2 }

$env:MOZJS_ARCHIVE = $MozjsArchive
$env:CARGO_TARGET_DIR = $TargetDir
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_INCREMENTAL = '0'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
$forkPatch = $ForkPath.Replace('\', '/')
$errLog = [System.IO.Path]::ChangeExtension($Log, '.err')
Remove-Item -ErrorAction SilentlyContinue $Log, $errLog

$p = Start-Process -FilePath $cargo `
    -ArgumentList @('build', '-j', "$Jobs", '--offline', '--config', "patch.crates-io.servo.path='$forkPatch/components/servo'") `
    -WorkingDirectory (Get-Location).Path `
    -NoNewWindow -PassThru `
    -RedirectStandardOutput $Log -RedirectStandardError $errLog
$p.WaitForExit()
$code = $p.ExitCode
Add-Content -Path $Log -Value "EXIT=$code" -Encoding ASCII
Write-Output "BUILD_EXIT=$code"
$exe = Join-Path $TargetDir 'debug\shell-launch.exe'
if (Test-Path $exe) {
    $f = Get-Item $exe
    Write-Output ("EXE=" + $f.FullName + " size=" + $f.Length)
    $h = Get-FileHash $exe -Algorithm SHA256
    Write-Output ("SHA256=" + $h.Hash)
}
exit $code
