param([Parameter(Mandatory=$true)][string]$Gui, [switch]$F5)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe = (Resolve-Path -LiteralPath $Gui).Path
$temp = Join-Path ([IO.Path]::GetTempPath()) ('tgsboom-window-' + [guid]::NewGuid())
$null = New-Item -Type Directory -Path $temp
$process = $null

function Find-Control($Root, [string]$Id) {
    $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, $Id)
    $Root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

try {
    $startInfo = [Diagnostics.ProcessStartInfo]::new($exe)
    $startInfo.UseShellExecute = $false
    $startInfo.WorkingDirectory = $temp
    $startInfo.EnvironmentVariables['APPDATA'] = Join-Path $temp 'roaming'
    $startInfo.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $temp 'local'
    $startInfo.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = Join-Path $temp 'webview'
    $startInfo.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--force-renderer-accessibility'
    $startInfo.EnvironmentVariables['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
    $startInfo.EnvironmentVariables['TELEGRAM_BOT_TOKEN'] = '123456:offline_window_fixture'
    $process = [Diagnostics.Process]::Start($startInfo)
    $deadline = [DateTime]::UtcNow.AddSeconds(45)
    $button = $null
    do {
        Start-Sleep -Milliseconds 250
        $process.Refresh()
        if ($process.HasExited) { throw "GUI exited before bootstrap: $($process.ExitCode)" }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
            $button = Find-Control $root 'start'
        }
    } until (($null -ne $button -and $button.Current.IsEnabled) -or [DateTime]::UtcNow -gt $deadline)
    if (-not $button -or -not $button.Current.IsEnabled) { throw 'GUI did not complete its Tauri bootstrap' }
    $format = Find-Control $root 'format'
    $cancel = Find-Control $root 'cancel'
    $folder = Find-Control $root 'output-root'
    if (-not $format.Current.IsEnabled -or $cancel.Current.IsEnabled -or -not $folder.Current.IsEnabled) { throw 'Unexpected idle control state' }
    $out = $folder.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
    if (-not $out) { throw 'No output directory was supplied by Rust' }
    $pack = Find-Control $root 'sticker-set'
    if ($F5) {
        Add-Type -AssemblyName System.Windows.Forms
        Add-Type -Name Foreground -Namespace TgsSmoke -MemberDefinition '[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();'
        $button.SetFocus()
        if ([TgsSmoke.Foreground]::GetForegroundWindow() -ne $process.MainWindowHandle) { throw 'Test GUI is not foreground; no key was sent.' }
        [System.Windows.Forms.SendKeys]::SendWait('{F5}')
    } else {
        $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    do {
        Start-Sleep -Milliseconds 100
        $invalid = $pack.Current.HelpText -and $pack.Current.HasKeyboardFocus
    } until ($invalid -or [DateTime]::UtcNow -gt $deadline)
    if (-not $invalid) {
        $focus = [System.Windows.Automation.AutomationElement]::FocusedElement.Current.AutomationId
        throw "Pack validation was not exposed by UI Automation (focus: $focus)"
    }
    if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(10000)) { throw 'GUI did not close normally' }
    if ($process.ExitCode -ne 0) { throw "GUI exited with $($process.ExitCode)" }
    Write-Output 'PASS: Windows GUI, WebView2 bootstrap, default output, idle controls, empty-pack validation and normal close'
} finally {
    if ($process -and -not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    if ($process) { $process.Dispose() }
    if (Test-Path -LiteralPath $temp) { Get-ChildItem -LiteralPath $temp -Force | Out-Null; Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue }
}
